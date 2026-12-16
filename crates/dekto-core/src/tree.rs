use crate::node_hash::{NodeMap, NodeSet};
use crate::{
    ApplyError, Batch, FIRST_NODE_ID, Kind, NodeId, Op, PROTOCOL_VERSION, Patch, Props, Reason,
    Resource,
};
use std::num::NonZeroU32;

mod changes;
mod containers;
mod controls;
mod lifecycle;
mod links;
mod lists;
mod props;
mod toolbars;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod metadata_validation_tests;

#[cfg(test)]
mod split_validation_tests;

#[cfg(test)]
mod outline_validation_tests;

#[cfg(test)]
mod stepper_tests;

pub use changes::{
    ChangeSet, InputReply, NodeChange, PaneCommand, SelectionEdge, SelectionReply, SliderReply,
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

/// Explicit retained content; roots cannot occur in a Create operation. Native code
/// registers roots, and `open_window` opens window roots (MW-1).
#[derive(Debug, Clone, PartialEq)]
// Keeping content inline avoids a heap allocation and pointer chase per rendered node.
pub enum NodeKind {
    /// Immutable window attachment point without props: a native root or a root
    /// `open_window` opened.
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

    /// Whether native state, with no commit, conceals this node: a pane that native
    /// collapse conceals under its current split parent, or a child of a toolbar `bar`
    /// (v58) that native overflow conceals, or that bar's `overflow` button while no
    /// `item` child is concealed. A detached node, or one under an ordinary parent,
    /// remains visible. Every visibility walk asks this one rule.
    #[must_use]
    pub fn natively_concealed(self) -> bool {
        let Some(parent) = self.node.parent else {
            return false;
        };
        let parent = self.tree.node(parent);
        let NodeKind::Element(Kind::View(parent_props)) = &parent.kind else {
            return false;
        };
        if parent_props.split.is_some() {
            return self
                .tree
                .panes
                .get(self.node.id)
                .is_some_and(|state| state.collapsed);
        }
        if parent_props.toolbar != Some(crate::Toolbar::Bar) {
            return false;
        }
        match common_props(&self.node.kind).and_then(|props| props.toolbar) {
            Some(crate::Toolbar::Item { .. } | crate::Toolbar::Space) => {
                self.tree.toolbars.conceals(self.node.id)
            }
            Some(crate::Toolbar::Overflow) => !self.tree.toolbars.has_rows(parent.id),
            Some(crate::Toolbar::Bar) | None => false,
        }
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

    #[expect(
        clippy::indexing_slicing,
        reason = "slots are created only by allocate and stay in bounds until journal rollback"
    )]
    fn entry(&mut self, slot: Slot) -> &mut Option<Node> {
        #[cfg(test)]
        STORAGE_ACCESSES.with(|accesses| accesses.set(accesses.get() + 1));
        debug_assert!(slot.0 < self.0.len());
        &mut self.0[slot.0]
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "live links and the identity map always name occupied entries"
    )]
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
    /// A toolbar child that apply unconcealed; rollback conceals it again.
    Concealed {
        child: NodeId,
        concealed: crate::toolbar::Concealed,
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
    StatusItems {
        root: NodeId,
        previous: Option<Box<crate::StatusItems>>,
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
    /// `open_window` registered a root in `slot`; rollback unregisters it.
    OpenedWindow {
        slot: Slot,
        reused: bool,
    },
    /// `close_window` retired the root that was in `slot`; boxed like other payloads.
    ClosedWindow {
        slot: Slot,
        closed: Box<ClosedWindow>,
    },
    Text {
        slot: Slot,
        text: String,
    },
    /// Raw text grew at its end from its first `kept` bytes, by at least one, so undoing
    /// it copies nothing, however long the text is.
    AppendedText {
        slot: Slot,
        kept: usize,
    },
    /// A Slider or Stepper declaration patch. Only these post native `value_change`
    /// snapshots; a controlled request journals `NumericRequest` instead.
    NumericPatch {
        id: NodeId,
        slot: Slot,
        props: NumericProps,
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
    /// A controlled Slider or Stepper request replaces the boxed declaration and live
    /// state atomically.
    NumericRequest {
        slot: Slot,
        props: NumericProps,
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

// The journal reserves one entry per op; a wider inverse costs every commit.
const _: () = assert!(size_of::<Undo>() <= 80);

/// Everything `close_window` removed, so rollback can put the root back as it was.
#[derive(Debug, Clone, PartialEq)]
struct ClosedWindow {
    node: Node,
    records: crate::menu_bar::ClosedRoot,
    /// The root's index in `Tree::roots`, which keeps registration order.
    position: usize,
}

/// A replaced Slider or Stepper declaration, boxed like the other journal payloads.
#[derive(Debug, Clone, PartialEq)]
enum NumericProps {
    Slider(Box<crate::SliderProps>),
    Stepper(Box<crate::StepperProps>),
}

impl NumericProps {
    /// The value revision of the replaced declaration's live state.
    fn revision(&self) -> u64 {
        match self {
            Self::Slider(props) => props.state.revision(),
            Self::Stepper(props) => props.state.revision(),
        }
    }

    /// The node kind that restores the replaced declaration.
    fn into_kind(self) -> Kind {
        match self {
            Self::Slider(props) => Kind::Slider(props),
            Self::Stepper(props) => Kind::Stepper(props),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
struct ReportMark {
    revision: u64,
    retired: Option<NodeId>,
    channel_retired: bool,
    /// The journal position, plus one, of the last crossed `Undo::Text` of this slot:
    /// the next whole replacement after the op being crossed. In padding, so a mark
    /// stays 48 bytes.
    replaced_text: Option<NonZeroU32>,
    change: Option<usize>,
}

const _: () = assert!(size_of::<ReportMark>() <= 48);

/// Slot-indexed report scratch; epochs avoid clearing untouched nodes each commit.
#[derive(Debug, Clone, PartialEq, Default)]
struct ReportMarks(Vec<ReportMark>);

impl ReportMarks {
    #[expect(
        clippy::indexing_slicing,
        reason = "every journal slot was allocated before report construction sizes the marks"
    )]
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
    toolbars: crate::toolbar::ToolbarStates,
    rows: NodeMap<crate::ListRowsState>,
    selections: NodeMap<crate::ListSelection>,
    total_selection_ranges: usize,
    free: Vec<Slot>,
    roots: Vec<Slot>,
    high_water: Option<NodeId>,
    // The last root `open_window` registered; window roots never repeat (MW-1).
    window_high_water: Option<NodeId>,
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
    /// Toolbar bars set with `bar`, whose children changed, or a direct child of which
    /// changed its `toolbar` declaration; a created bar has no children until an append
    /// marks it. Entries may have lost the declaration or died since.
    toolbars: NodeSet,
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
            toolbars,
            tables,
            outline_rows,
            outline_lists,
            rows_children,
            metadata,
            rows,
        } = self;
        splits.is_empty()
            && toolbars.is_empty()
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
            toolbars,
            tables,
            outline_rows,
            outline_lists,
            rows_children,
            metadata,
            rows,
        } = self;
        splits.clear();
        toolbars.clear();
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
    /// Admitted `Op::Focus` requests, also those whose target a later op destroyed.
    focuses: Vec<crate::FocusRequest>,
    /// Admitted `Op::SetSplitPane` requests.
    splits: Vec<PaneCommand>,
    /// Rows that joined, left or moved within a selectable list.
    selection_edges: Vec<SelectionEdge>,
    /// Windows the batch opened or closed, in op order; a window it both opened and
    /// closed has no entry.
    windows: Vec<crate::WindowChange>,
}

impl Outputs {
    fn is_empty(&self) -> bool {
        let Self {
            scrolls,
            focuses,
            splits,
            selection_edges,
            windows,
        } = self;
        scrolls.is_empty()
            && focuses.is_empty()
            && splits.is_empty()
            && selection_edges.is_empty()
            && windows.is_empty()
    }

    fn clear(&mut self) {
        let Self {
            scrolls,
            focuses,
            splits,
            selection_edges,
            windows,
        } = self;
        scrolls.clear();
        focuses.clear();
        splits.clear();
        selection_edges.clear();
        windows.clear();
    }

    /// Moves the accepted batch's queued scroll, focus and split requests, its selection
    /// edge records and its window changes into `changes`, leaving the per-batch
    /// buffers empty. A focus request survives only if its target is in `live`, the
    /// identities left after the batch.
    fn hand_off(&mut self, live: &NodeMap<Slot>, changes: &mut ChangeSet) {
        changes.list_scrolls.append(&mut self.scrolls);
        changes.focuses.extend(
            self.focuses
                .drain(..)
                .filter(|request| live.contains_key(&request.id)),
        );
        changes.selection_edges = std::mem::take(&mut self.selection_edges);
        changes.split_requests.append(&mut self.splits);
        changes.windows.append(&mut self.windows);
    }
}

/// Tree totals a failed batch restores; the journal restores everything else.
#[derive(Clone, Copy)]
struct Totals {
    high_water: Option<NodeId>,
    window_high_water: Option<NodeId>,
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
            toolbars,
            rows,
            selections,
            total_selection_ranges,
            free,
            roots,
            high_water,
            window_high_water,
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
            && *toolbars == other.toolbars
            && *selections == other.selections
            && *total_selection_ranges == other.total_selection_ranges
            && *slots == other.slots
            && *ids == other.ids
            && *free == other.free
            && *roots == other.roots
            && *high_water == other.high_water
            && *window_high_water == other.window_high_water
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

    /// Returns borrowed roots in registration order: native roots and the open windows
    /// `open_window` registered (MW-1). A closed window leaves the sequence.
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

    /// Retained status items of a native root (TRAY-1). `None` means it declares none: an
    /// empty declaration is stored as no entry, so it equals never having declared.
    #[must_use]
    pub fn status_items(&self, root: NodeId) -> Option<&crate::StatusItems> {
        self.declarations.status_items(root)
    }

    /// Retained title and edited state; absence preserves the native initial title.
    #[must_use]
    pub fn window_declaration(&self, root: NodeId) -> Option<&crate::WindowDeclaration> {
        self.declarations.window(root)
    }

    /// The spec `root` was opened with, while it is a window `open_window` opened;
    /// `None` for a native root, a closed window or any other identity (MW-1).
    #[must_use]
    pub fn window_spec(&self, root: NodeId) -> Option<crate::WindowSpec> {
        self.declarations.spec(root)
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
                | Op::Text { text, .. }
                | Op::AppendText { text, .. } => text.len(),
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
            window_high_water: self.window_high_water,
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
        if let Err(reason) = self.finish_ops(&mut journal) {
            self.abort(journal, saved);
            return Err(fail(reason));
        }
        self.batch.requests.clear();
        self.batch.touched.clear();
        self.revision = revision;
        let mut changes = self.changes(&journal, previous_high_water);
        self.batch.outputs.hand_off(&self.ids, &mut changes);
        changes.created_images = created_images;
        journal.clear();
        self.journal = journal;
        Ok(changes)
    }

    /// The batch-end checks, then the selection requests the ops queued.
    fn finish_ops(&mut self, journal: &mut Vec<Undo>) -> Result<(), Reason> {
        self.validate_split_counts()
            .and_then(|()| self.validate_toolbars())
            .and_then(|()| self.validate_list_counts())
            .and_then(|()| self.validate_outline_rows())
            .and_then(|()| self.validate_tables())
            .and_then(|()| self.apply_selection_requests(journal))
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
        self.window_high_water = saved.window_high_water;
        self.text_bytes = saved.text_bytes;
        self.image_bytes = saved.image_bytes;
        self.list_metadata_entries = saved.list_metadata_entries;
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

    /// The raw text node `id` and its length in bytes.
    fn raw_target(&self, id: NodeId) -> Result<(Slot, usize), Reason> {
        let slot = self.slot(id)?;
        match &self.node(slot).kind {
            NodeKind::Element(Kind::Raw(text)) => Ok((slot, text.len())),
            _ => Err(Reason::Kind { id }),
        }
    }

    /// The string of a raw text node, which `raw_target` or the journal named.
    fn raw_mut(&mut self, slot: Slot) -> &mut String {
        let NodeKind::Element(Kind::Raw(text)) = &mut self.node_mut(slot).kind else {
            unreachable!("a text op's target is raw and never changes kind");
        };
        text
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

    fn apply_op(&mut self, op: Op, journal: &mut Vec<Undo>) -> Result<(), Reason> {
        match op {
            Op::MenuBar { root, menu } => self.declare_menu_bar(root, menu, journal)?,
            Op::StatusItems { root, items } => self.declare_status_items(root, items, journal)?,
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
            Op::OpenWindow { root, window } => self.open_window(root, window, journal)?,
            Op::CloseWindow { root } => self.close_window(root, journal)?,
            Op::ScrollList(request) => {
                if !self.ids.contains_key(&request.id) {
                    return Err(Reason::Missing { id: request.id });
                }
                if !self.batch.requests.scrolls.insert(request.id) {
                    return Err(Reason::ScrollRequest { id: request.id });
                }
                self.batch.outputs.scrolls.push(request);
            }
            Op::Focus(request) => {
                let slot = self.slot(request.id)?;
                if common_props(&self.node(slot).kind).is_none() {
                    return Err(Reason::Kind { id: request.id });
                }
                self.batch.outputs.focuses.push(request);
            }
            Op::ListRows(request) => self.apply_rows(&request, journal)?,
            Op::SetListSelection(request) => self.request_list_selection(*request)?,
            Op::SetSplitPane(request) => self.request_split_pane(request, journal)?,
            Op::Create { id, kind } => self.apply_create(id, kind, journal)?,
            Op::Patch { id, props } => self.apply_patch_and_modes(id, props, journal)?,
            Op::Text { id, text } => {
                let (slot, old) = self.raw_target(id)?;
                self.text_bytes = self.text_total(old, text.len())?;
                let previous = std::mem::replace(self.raw_mut(slot), text);
                journal.push(Undo::Text {
                    slot,
                    text: previous,
                });
            }
            Op::AppendText { id, text } => {
                let (slot, kept) = self.raw_target(id)?;
                // Both are bounded, the piece by the batch's text limit, so the sum fits.
                self.text_bytes = self.text_total(kept, kept + text.len())?;
                // An empty piece changes nothing, and the batch pays no byte for it. Were it
                // journaled, the report could compare a long text once for each of them.
                if !text.is_empty() {
                    self.raw_mut(slot).push_str(&text);
                    journal.push(Undo::AppendedText { slot, kept });
                }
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
                // Only children of a bar are concealed, so a removed child is pruned
                // here, and a destroyed one (whose subtree root must be detached) in
                // `destroy`.
                self.prune_concealed(child, journal);
            }
            Op::Destroy { id } => {
                self.destroy(id, journal)?;
            }
            Op::SetInputState(request) => self.set_input_state(request, journal)?,
            Op::SetStepperValue(request) => {
                self.request_numeric_value::<crate::StepperProps>(&request, journal)?;
            }
            Op::SetSliderValue(request) => {
                self.request_numeric_value::<crate::SliderProps>(&request, journal)?;
            }
        }
        Ok(())
    }

    fn declare_menu_bar(
        &mut self,
        root: NodeId,
        menu: Option<Box<crate::MenuBar>>,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let slot = self.slot(root)?;
        // The menu bar is app-wide, so only a native root declares it (MW-1).
        if !matches!(self.node(slot).kind, NodeKind::Root) || self.declarations.spec(root).is_some()
        {
            return Err(Reason::Kind { id: root });
        }
        if let Some(menu) = &menu {
            menu.validate()
                .map_err(|reason| Reason::MenuBar { root, reason })?;
        }
        let previous = self.declarations.replace_menu(root, menu);
        journal.push(Undo::MenuBar { root, previous });
        Ok(())
    }

    fn declare_status_items(
        &mut self,
        root: NodeId,
        items: Box<crate::StatusItems>,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let slot = self.slot(root)?;
        // Status items are app-wide, as the menu bar is, so only a native root declares
        // them (TRAY-1).
        if !matches!(self.node(slot).kind, NodeKind::Root) || self.declarations.spec(root).is_some()
        {
            return Err(Reason::Kind { id: root });
        }
        items
            .validate()
            .map_err(|reason| Reason::StatusItems { root, reason })?;
        let items = (!items.items.is_empty()).then_some(items);
        let previous = self.declarations.replace_status_items(root, items);
        journal.push(Undo::StatusItems { root, previous });
        Ok(())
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
                Undo::Concealed { child, concealed } => self.toolbars.insert(child, concealed),
                Undo::MenuBar { root, previous } => {
                    self.declarations.replace_menu(root, previous);
                }
                Undo::StatusItems { root, previous } => {
                    self.declarations.replace_status_items(root, previous);
                }
                Undo::Window { root, previous } => {
                    self.declarations.replace_window(root, previous);
                }
                Undo::Selection { id, previous, .. } => self.restore_selection(id, previous),
                Undo::Rows { id, previous, .. } => self.restore_rows(id, previous),
                Undo::Created { slot, reused } => self.rollback_created(slot, reused),
                Undo::OpenedWindow { slot, reused } => self.rollback_opened_window(slot, reused),
                Undo::ClosedWindow { slot, closed } => self.rollback_closed_window(slot, *closed),
                Undo::Text { slot, text } => *self.raw_mut(slot) = text,
                // `kept` was the length of this very string, so it is a boundary of it.
                Undo::AppendedText { slot, kept } => self.raw_mut(slot).truncate(kept),
                Undo::NumericPatch { slot, props, .. } | Undo::NumericRequest { slot, props } => {
                    self.node_mut(slot).kind = NodeKind::Element(props.into_kind());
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

fn common_props(kind: &NodeKind) -> Option<&Props> {
    match kind {
        NodeKind::Element(kind) => kind_props(kind),
        NodeKind::Root => None,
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

fn charge_batch_metadata(op: &Op, entries: &mut usize) -> Result<(), Reason> {
    *entries = entries.saturating_add(crate::protocol::submitted_metadata_entries(op));
    limit(
        Resource::BatchListMetadataEntries,
        *entries,
        crate::MAX_BATCH_LIST_METADATA_ENTRIES,
    )?;
    Ok(())
}
