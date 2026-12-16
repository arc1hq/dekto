//! Splits one commit's [`ChangeSet`] by window (MW-1), on the main thread, after
//! `Tree::apply` and with nothing from JS. It names no GPUI type, so it is tested
//! without a window (`check:repo` keeps it engine-free).
//!
//! A node's **owner** is the window whose renderer keeps, or would keep, its derived
//! state: for an attached node, the window root its parent chain ends at; for a detached
//! one (detached subtrees may persist), the window that already holds it, else the main
//! window, as the one renderer derived detached Views before windows existed. The
//! router remembers the holder of every live node a secondary window holds; the main
//! window is the default and needs no entry, so an app without secondary windows keeps
//! the map empty and takes the fast path: its change set goes to the main window by
//! move, with no lookup.
//!
//! A live node whose owner differs from its holder was moved across windows (legal on
//! the wire, never emitted by React). Its whole core subtree is **transplanted**: each
//! node the old holder may have derived is released there as on destroy, and the new
//! owner adopts the subtree's root as the list precedent realises a row. A transplant
//! costs its moved subtree once, like a destroy.

use dekto_core::{ChangeSet, NodeChange, NodeId, NodeKind, NodeMap, NodeRef, NodeSet, Tree};

/// Remembers which secondary window holds each live node it routed there, across
/// commits.
pub(crate) struct WindowRouter {
    /// The session's native root: the main window, every node's default holder.
    main: NodeId,
    /// The secondary window root that holds each node routed away from the main window.
    /// Roots are never reused (a closed root's ID retires for good), so an entry naming
    /// a closed window cannot alias a later one: it reaches no renderer until the node
    /// is attached again or destroyed.
    held: NodeMap<NodeId>,
    counters: Counters,
}

/// Work the router did since it was made. Read by tests and the benchmark gates; the
/// fast path adds nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    /// Commits that took the routed path.
    pub(crate) splits: usize,
    /// Nodes visited by owner walks; memoized, so at most one per distinct node per
    /// commit.
    pub(crate) walk_steps: usize,
    /// Nodes visited by transplant walks.
    pub(crate) moved: usize,
}

/// Where one commit's changes go.
#[derive(Debug)]
pub(crate) enum Routed {
    /// No secondary window is open and none holds a node: the whole change set, moved.
    Main(ChangeSet),
    /// The change set split by window.
    Split(Split),
}

/// One commit's change set split by window.
#[derive(Debug)]
pub(crate) struct Split {
    /// The main window's slice. It carries the session's parts unchanged: `menu_bar`,
    /// `status_items`, `window`, `windows` and every `retired_channels` entry, whichever
    /// window holds the channel, because the session reports them once.
    pub(crate) main: Slice,
    /// Every other window's slice, in the order of first use; each has something in it,
    /// because a slice is made only to take a change. A slice may
    /// name a window that has no surface (not opened yet by the platform, or closed);
    /// its renderer work has nowhere to go.
    pub(crate) windows: Vec<Slice>,
}

/// One window's share of a commit.
#[derive(Debug)]
pub(crate) struct Slice {
    /// The window root.
    pub(crate) root: NodeId,
    /// What the window's renderer applies. `live` names only nodes this window owns
    /// after the commit, and never another window's root. `destroyed` holds the nodes
    /// this window held that the commit destroyed, then the nodes it held that moved to
    /// another window: for this window both are gone, and both end as on destroy.
    /// `created_images` is the commit's.
    pub(crate) changes: ChangeSet,
    /// What the commit moves into this window. The renderer takes it in before it applies
    /// `changes`.
    pub(crate) adopted: Adopted,
}

/// What one commit moves into a window from the others.
#[derive(Debug, Default)]
pub(crate) struct Adopted {
    /// The topmost node of each subtree moved here, also in `changes.live` with `parent`
    /// set. The subtree may hold nodes this window held before.
    pub(crate) roots: Vec<NodeId>,
    /// Every node another window held and this one now does: the ones that window finds in
    /// its `changes.destroyed`. Never a node the commit created, nor one this window held.
    pub(crate) nodes: Vec<NodeId>,
}

impl Slice {
    fn new(root: NodeId, created_images: bool) -> Self {
        Self {
            root,
            changes: ChangeSet {
                created_images,
                ..ChangeSet::default()
            },
            adopted: Adopted::default(),
        }
    }
}

impl WindowRouter {
    /// A router for a session whose main window draws the native root `main`.
    pub(crate) fn new(main: NodeId) -> Self {
        Self {
            main,
            held: NodeMap::default(),
            counters: Counters::default(),
        }
    }

    /// Splits `changes`, which `tree` just returned, by window. With one root in `tree`
    /// and no node held elsewhere this is O(1) and returns `changes` itself. Otherwise
    /// each change costs O(1) amortized beyond the memoized owner walks, and each
    /// transplant its moved subtree.
    pub(crate) fn route(&mut self, tree: &Tree, changes: ChangeSet) -> Routed {
        if self.held.is_empty() && tree.roots().nth(1).is_none() {
            return Routed::Main(changes);
        }
        Routed::Split(self.split(tree, changes))
    }

    /// The router's work so far.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn counters(&self) -> Counters {
        self.counters
    }

    // Out of line, so the fast path in `route` stays a test and a move.
    #[inline(never)]
    fn split(&mut self, tree: &Tree, mut changes: ChangeSet) -> Split {
        self.counters.splits += 1;
        let mut pass = Pass::new(self.main, changes.created_images);
        let live = std::mem::take(&mut changes.live);
        // Owners and holders first, before any holder changes.
        let mut owners = Vec::with_capacity(live.len());
        let mut candidates = NodeSet::default();
        let mut created = NodeSet::default();
        for change in &live {
            let node = live_node(tree, change.id);
            let owner = pass.owner(self, node);
            owners.push(owner);
            if change.created {
                created.insert(change.id);
            } else if self.holder(node) != owner {
                candidates.insert(change.id);
            }
        }
        // Requests, edges and channels may name nodes this commit destroys, whose
        // holders the destroyed pass below forgets.
        self.route_requests(tree, &mut pass, &mut changes);
        let retired = std::mem::take(&mut changes.retired_channels);
        for &id in &retired {
            let target = self.target(tree, &mut pass, id);
            if target != self.main {
                pass.slice(target).changes.retired_channels.push(id);
            }
        }
        self.transplant(tree, &mut pass, &live, &owners, &candidates, &created);
        for (change, owner) in live.into_iter().zip(owners) {
            if change.created && owner != self.main {
                self.held.insert(change.id, owner);
            }
            pass.slice(owner).changes.live.push(change);
        }
        for id in std::mem::take(&mut changes.destroyed) {
            let holder = self.held.remove(&id).unwrap_or(self.main);
            pass.slice(holder).changes.destroyed.push(id);
        }
        pass.finish(changes, retired)
    }

    /// Routes the pane, list, scroll and focus requests, the selection edges and the posted
    /// value and selection events to the window of the node or list each names.
    fn route_requests(&mut self, tree: &Tree, pass: &mut Pass, changes: &mut ChangeSet) {
        for command in std::mem::take(&mut changes.split_requests) {
            let target = self.target(tree, pass, command.id);
            pass.slice(target).changes.split_requests.push(command);
        }
        for request in std::mem::take(&mut changes.list_scrolls) {
            let target = self.target(tree, pass, request.id);
            pass.slice(target).changes.list_scrolls.push(request);
        }
        for request in std::mem::take(&mut changes.focuses) {
            let target = self.target(tree, pass, request.id);
            pass.slice(target).changes.focuses.push(request);
        }
        for splice in std::mem::take(&mut changes.list_splices) {
            let target = self.target(tree, pass, splice.0);
            pass.slice(target).changes.list_splices.push(splice);
        }
        for id in std::mem::take(&mut changes.list_resets) {
            let target = self.target(tree, pass, id);
            pass.slice(target).changes.list_resets.push(id);
        }
        for edge in std::mem::take(&mut changes.selection_edges) {
            let target = self.target(tree, pass, edge.list);
            pass.slice(target).changes.selection_edges.push(edge);
        }
        for event in std::mem::take(&mut changes.slider_events) {
            let target = self.target(tree, pass, event.node);
            pass.slice(target).changes.slider_events.push(event);
        }
        for event in std::mem::take(&mut changes.selection_events) {
            let target = self.target(tree, pass, event.node);
            pass.slice(target).changes.selection_events.push(event);
        }
    }

    /// The owner of `id` when it is live, else the window that held it before this
    /// commit's destroys are forgotten.
    fn target(&mut self, tree: &Tree, pass: &mut Pass, id: NodeId) -> NodeId {
        match tree.get(id) {
            Some(node) => pass.owner(self, node),
            None => self.held.get(&id).copied().unwrap_or(self.main),
        }
    }

    /// The window that held `node` before this commit: a window root holds itself.
    fn holder(&self, node: NodeRef<'_>) -> NodeId {
        if matches!(node.kind(), NodeKind::Root) {
            return node.id();
        }
        self.held.get(&node.id()).copied().unwrap_or(self.main)
    }

    /// Moves every subtree whose root changed window. Only the topmost moved node of a
    /// chain starts a walk, so the walks are disjoint and cost the moved nodes once.
    fn transplant(
        &mut self,
        tree: &Tree,
        pass: &mut Pass,
        live: &[NodeChange],
        owners: &[NodeId],
        candidates: &NodeSet,
        created: &NodeSet,
    ) {
        if candidates.is_empty() {
            return;
        }
        let mut below = NodeMap::default();
        for (change, &owner) in live.iter().zip(owners) {
            if !candidates.contains(&change.id) {
                continue;
            }
            let node = live_node(tree, change.id);
            if node
                .parent()
                .is_some_and(|parent| under_candidate(parent, candidates, &mut below))
            {
                continue;
            }
            pass.slice(owner).adopted.roots.push(change.id);
            let mut stack = vec![node];
            while let Some(node) = stack.pop() {
                self.counters.moved += 1;
                let id = node.id();
                let holder = self.held.get(&id).copied().unwrap_or(self.main);
                // A node created by this commit was never derived by any window.
                if holder != owner && !created.contains(&id) {
                    pass.slice(holder).changes.destroyed.push(id);
                    pass.slice(owner).adopted.nodes.push(id);
                }
                if owner == self.main {
                    self.held.remove(&id);
                } else {
                    self.held.insert(id, owner);
                }
                stack.extend(node.children());
            }
        }
    }
}

/// Whether `node` or an ancestor is in `candidates`, memoized in `below` per commit.
fn under_candidate(node: NodeRef<'_>, candidates: &NodeSet, below: &mut NodeMap<bool>) -> bool {
    let mut path = Vec::new();
    let mut cursor = Some(node);
    let mut found = false;
    while let Some(node) = cursor {
        if let Some(&known) = below.get(&node.id()) {
            found = known;
            break;
        }
        path.push(node.id());
        if candidates.contains(&node.id()) {
            found = true;
            break;
        }
        cursor = node.parent();
    }
    for id in path {
        below.insert(id, found);
    }
    found
}

/// One routed commit's working state.
struct Pass {
    main: NodeId,
    /// The owner of every node an owner walk passed, for this commit.
    owners: NodeMap<NodeId>,
    walk: Vec<NodeId>,
    main_slice: Slice,
    windows: Vec<Slice>,
    /// The index in `windows` of each window root's slice.
    index: NodeMap<usize>,
}

impl Pass {
    fn new(main: NodeId, created_images: bool) -> Self {
        Self {
            main,
            owners: NodeMap::default(),
            walk: Vec::new(),
            main_slice: Slice::new(main, created_images),
            windows: Vec::new(),
            index: NodeMap::default(),
        }
    }

    /// The owner of the live `node`: the root its parent chain ends at, or the holder
    /// of the detached node the chain ends at.
    fn owner(&mut self, router: &mut WindowRouter, node: NodeRef<'_>) -> NodeId {
        let mut cursor = node;
        let owner = loop {
            if let Some(&owner) = self.owners.get(&cursor.id()) {
                break owner;
            }
            router.counters.walk_steps += 1;
            self.walk.push(cursor.id());
            if matches!(cursor.kind(), NodeKind::Root) {
                break cursor.id();
            }
            match cursor.parent() {
                Some(parent) => cursor = parent,
                None => break router.holder(cursor),
            }
        };
        for id in self.walk.drain(..) {
            self.owners.insert(id, owner);
        }
        owner
    }

    fn slice(&mut self, root: NodeId) -> &mut Slice {
        if root == self.main {
            return &mut self.main_slice;
        }
        let created_images = self.main_slice.changes.created_images;
        let next = self.windows.len();
        let index = *self.index.entry(root).or_insert(next);
        if index == next {
            self.windows.push(Slice::new(root, created_images));
        }
        #[expect(
            clippy::indexing_slicing,
            reason = "`index` maps each root to the slice pushed for it, and slices are never removed"
        )]
        &mut self.windows[index]
    }

    /// The split: the main slice takes the session's parts of `rest` and all of
    /// `retired`.
    fn finish(mut self, rest: ChangeSet, retired: Vec<NodeId>) -> Split {
        let main = &mut self.main_slice.changes;
        main.menu_bar = rest.menu_bar;
        main.status_items = rest.status_items;
        main.window = rest.window;
        main.windows = rest.windows;
        main.retired_channels = retired;
        Split {
            main: self.main_slice,
            windows: self.windows,
        }
    }
}

fn live_node(tree: &Tree, id: NodeId) -> NodeRef<'_> {
    tree.get(id)
        .unwrap_or_else(|| unreachable!("a change set's live entries name live nodes"))
}
