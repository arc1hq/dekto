//! Synthetic semantics and physical window geometry built only for an active
//! platform adapter. All input here is Rust-owned state.
use super::{
    Renderer, is_secure,
    layout::Origin,
    nodes::{Content, Slot},
    props,
};
use dekto_core::{
    Accessibility, AccessibilityLive, AccessibilityRole, AccessibilityText, Checked, NodeId,
    NodeMap, Props, Tree,
};
use gpui::{
    A11ySubtreeBuilder, Bounds, Pixels,
    accesskit::{self, Node, Role},
};
#[cfg(debug_assertions)]
use std::collections::HashSet;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// A frame-local handoff: the host drains what its child built in prepaint, and the
/// child's paint then drains the action targets the host published.
/// Constructed only while accessibility is active, so inactive frames allocate nothing.
#[derive(Clone, Default)]
pub(crate) struct SharedSnapshot(Rc<RefCell<Shared>>);

#[derive(Default)]
struct Shared {
    snapshot: Option<FrameSnapshot>,
    targets: Vec<actions::Target>,
}

/// Renderer-owned because the host handoff is recreated on every render. Dirty
/// signals cover commits, wheel offsets and overlays; the key covers existing
/// geometry generations, focus and native edits without walking the node tree.
#[derive(Default)]
pub(super) struct Cache {
    key: Option<Key>,
    snapshot: Option<Rc<Snapshot>>,
    /// A native numeric change (pointer, key or assistive technology) since the cached
    /// snapshot read its values. It moves neither the tree revision nor the layout,
    /// so the next quiet frame refreshes only the published numeric control values.
    stale_values: bool,
    /// Content summaries of unlabelled headings, and of unlabelled nodes with a
    /// tooltip, reused by every build until a batch lands. Interior so a build, which
    /// reads the renderer, can fill it.
    contents: Cell<ContentNames>,
    /// The popover layers the cached snapshot placed, rechecked on every quiet frame.
    popovers: Vec<popovers::PlacedPopover>,
    /// Set by each build pass and taken by the paint that follows it, which checks
    /// `popovers` against the boxes it has just drawn.
    validated: Option<popovers::Validated>,
}

/// Content-only summaries (`lists::Scope::Content`) for one tree revision: a heading's
/// derived name, or what decides whether a tooltip names its node. Such a summary
/// reads only core state that changes solely by an accepted batch (kinds, raw text,
/// children, `hidden`, `press`, `focusable` and declarations; never a field's live
/// value or a slider's position, which are controls it skips), and every accepted
/// batch advances `Tree::revision`. So one entry stays exact for its revision, and
/// scrolling, focus or hover frames publish such a node without walking it.
#[derive(Default)]
struct ContentNames {
    revision: Option<u64>,
    names: NodeMap<Box<str>>,
}

impl Cache {
    /// The content-only summary of `node`, derived at most once per tree revision.
    fn content_name(&self, tree: &Tree, node: dekto_core::NodeRef<'_>) -> String {
        let mut contents = self.contents.take();
        if contents.revision != Some(tree.revision()) {
            // Any batch may have changed any node's subtree or reused its id.
            contents.names.clear();
            contents.revision = Some(tree.revision());
        }
        let name = contents
            .names
            .entry(node.id())
            .or_insert_with(|| lists::summary(tree, node, lists::Scope::Content).into())
            .to_string();
        self.contents.set(contents);
        name
    }
}

/// Changed frames own their nodes so publication can move them into GPUI. Only
/// quiet frames share the renderer's reusable snapshot.
#[allow(
    clippy::large_enum_variant,
    reason = "one per surface; boxing would allocate per rebuilt frame"
)]
enum FrameSnapshot {
    Fresh(Snapshot),
    Cached(Rc<Snapshot>),
}

impl FrameSnapshot {
    fn publish(self, map: impl FnMut(actions::ActionTarget) -> accesskit::NodeId) -> Publication {
        match self {
            Self::Fresh(snapshot) => snapshot.publish(map),
            Self::Cached(snapshot) => snapshot.publish_cached(map),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    layout: u64,
    bounds: Bounds<Pixels>,
    scale: u32,
    focus: Option<NodeId>,
    edit: Option<u64>,
    /// The date fields' locale revision: their published long dates speak it.
    locale: u64,
}

impl SharedSnapshot {
    pub(crate) fn build(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        bounds: Bounds<Pixels>,
        scale: f32,
    ) {
        let key = Key {
            layout: renderer.layout.generation(),
            bounds,
            scale: scale.to_bits(),
            focus: renderer.focus.target,
            edit: renderer.focus.target.and_then(|id| {
                tree.edit_state(id)
                    .map(dekto_core::editing::EditState::revision)
            }),
            locale: renderer.date_fields.locale_revision(),
        };
        let stale_values = std::mem::take(&mut renderer.a11y_cache.stale_values);
        // A refresh rewrites cached numeric and divider entries in place, so it needs
        // every one of them still live; the layout and focus key alone do not prove
        // that. Divider values are computed once here, for the check and the refresh.
        let divider_values = renderer
            .a11y_cache
            .snapshot
            .as_ref()
            .filter(|_| stale_values)
            .map(|snapshot| snapshot.divider_values(tree, renderer));
        let refreshable = !stale_values
            || renderer
                .a11y_cache
                .snapshot
                .as_ref()
                .is_none_or(|snapshot| {
                    snapshot.native_values_live(tree)
                        && divider_values.as_ref().is_some_and(Option::is_some)
                });
        // A popover's placed box follows its anchor's painted box, which no key covers.
        let placed = || {
            renderer
                .a11y_cache
                .popovers
                .iter()
                .all(|popover| popover.current(renderer, bounds, scale))
        };
        let changed = renderer.a11y_dirty
            || renderer.a11y_cache.key != Some(key)
            || !refreshable
            || !placed();
        let snapshot = if changed {
            // Continuous scrolling/typing must pay only build + move, as before
            // caching. Discard stale data rather than cloning fresh nodes to keep it.
            renderer.a11y_cache.snapshot = None;
            renderer.counters.a11y_builds += 1;
            let mut snapshot = Snapshot::build(tree, renderer, bounds, scale);
            renderer.a11y_cache.popovers = std::mem::take(&mut snapshot.popovers);
            renderer.a11y_cache.key = Some(key);
            renderer.a11y_dirty = false;
            FrameSnapshot::Fresh(snapshot)
        } else {
            let snapshot = if let Some(snapshot) = &mut renderer.a11y_cache.snapshot {
                if stale_values {
                    let Some(Some(values)) = &divider_values else {
                        unreachable!("refreshable computed the cached snapshot's values");
                    };
                    // A drag frame costs one write per published numeric control and divider,
                    // not a build. The previous frame's handoff has normally released
                    // its share; if not, the snapshot is copied rather than changed
                    // under it.
                    let snapshot = Rc::make_mut(snapshot);
                    snapshot.refresh_native_values(tree, &renderer.date_fields);
                    snapshot.refresh_divider_values(values);
                }
                Rc::clone(snapshot)
            } else {
                renderer.counters.a11y_builds += 1;
                let mut snapshot = Snapshot::build(tree, renderer, bounds, scale);
                renderer.a11y_cache.popovers = std::mem::take(&mut snapshot.popovers);
                let snapshot = Rc::new(snapshot);
                renderer.a11y_cache.snapshot = Some(Rc::clone(&snapshot));
                snapshot
            };
            FrameSnapshot::Cached(snapshot)
        };
        renderer.a11y_cache.validated = Some(popovers::Validated {
            viewport: bounds,
            scale,
        });
        let mut shared = self.0.borrow_mut();
        shared.snapshot = Some(snapshot);
        // A frame whose host never emits must not register the previous frame's nodes.
        shared.targets.clear();
    }

    /// Publishes this frame's snapshot under the host, then `notice` (the stop notice's
    /// node, while the app is stopped) as the host's last child. Every node GPUI made a
    /// child of the host before this call stays one, so no node of the update is left
    /// without a parent, which AccessKit's consumer rejects with a panic.
    pub(crate) fn emit(&self, builder: &mut impl HostBuilder, notice: Option<Node>) {
        let mut shared = self.0.borrow_mut();
        if let Some(snapshot) = shared.snapshot.take() {
            // GPUI runs this after the host's element children have pushed their own
            // nodes onto it (crates/gpui/src/element.rs:437-507).
            let elements = builder.parent_node().children().to_vec();
            let mut publication = snapshot.publish(|id| builder.synthetic_node_id(id));
            if let Some(mut notice) = notice {
                // The notice covers the window, as the host does.
                if let Some(bounds) = builder.parent_node().bounds() {
                    notice.set_bounds(bounds);
                }
                publication.push_root(builder.synthetic_node_id(NOTICE_KEY), notice);
            }
            for (id, node) in publication.nodes.drain(..) {
                let pushed = builder.push_child(id, node);
                debug_assert!(pushed, "synthetic identities are unique within the host");
            }
            // push_child appends every node to the host. Overwrite that flat list
            // after all pushes, or descendants would have two parents.
            publication.attach(builder.parent_node(), &elements);
            shared.targets = publication.targets;
        }
    }

    /// The nodes this frame published with the actions each advertises, drained so
    /// that a frame registers each listener once. Empty unless `active`, the adapter
    /// state at paint, so an inactive window never accumulates listeners that only an
    /// active frame's start would clear.
    pub(crate) fn take_targets(&self, active: bool) -> Vec<actions::Target> {
        let targets = std::mem::take(&mut self.0.borrow_mut().targets);
        if active { targets } else { Vec::new() }
    }
}

/// The stop notice's synthetic key. No `ActionTarget` hashes the same (its `Hash`):
/// core ids stay below `MAX_ID`, and row and divider keys hash more than one word.
const NOTICE_KEY: u64 = u64::MAX - 2;

/// What [`SharedSnapshot::emit`] uses of GPUI's subtree builder, so tests can run
/// `emit` against a model of the builder: the test platform never activates
/// accessibility, and only GPUI constructs a builder.
pub(crate) trait HostBuilder {
    /// A node id derived from the host's id and `key`, the same for the same pair.
    fn synthetic_node_id(&self, key: impl std::hash::Hash) -> accesskit::NodeId;

    /// Adds `node` to the update and appends `id` to the host's children; `false`,
    /// and nothing added, when `id` is already in the update.
    fn push_child(&mut self, id: accesskit::NodeId, node: Node) -> bool;

    /// The host's own node.
    fn parent_node(&mut self) -> &mut Node;
}

impl HostBuilder for A11ySubtreeBuilder<'_> {
    fn synthetic_node_id(&self, key: impl std::hash::Hash) -> accesskit::NodeId {
        A11ySubtreeBuilder::synthetic_node_id(self, key)
    }

    fn push_child(&mut self, id: accesskit::NodeId, node: Node) -> bool {
        A11ySubtreeBuilder::push_child(self, id, node)
    }

    fn parent_node(&mut self) -> &mut Node {
        A11ySubtreeBuilder::parent_node(self)
    }
}

impl Renderer {
    /// Records a native Slider, Stepper or split pane change for the accessibility snapshot.
    /// Call it on every change the renderer makes through `Tree::set_slider_value`, `Tree::adjust_stepper`,
    /// a date edit (`Tree::step_stepper_date`, `Tree::set_stepper_date`) or
    /// `Tree::set_pane_state`: the next quiet frame refreshes published values in place.
    pub(super) fn a11y_values_changed(&mut self) {
        self.a11y_cache.stale_values = true;
    }

    /// Records a native list selection change for the accessibility snapshot. Call it
    /// on every change the renderer makes through `Tree::select_rows`: such a change
    /// moves neither the tree revision nor the layout, yet changes published
    /// `selected` states and, while the list is focused, the active descendant. The
    /// next frame rebuilds the snapshot once, as a committed change does; quiet frames
    /// after it reuse the cache.
    pub(super) fn a11y_selection_changed(&mut self) {
        self.a11y_dirty = true;
    }

    /// Records an assistive text set's edit for the accessibility snapshot. The cache
    /// key follows only the focus target's edit revision, and the set may edit an
    /// unfocused input, whose published value would otherwise stay stale until an
    /// unrelated change, though the client reads it back at once. The next frame
    /// rebuilds the snapshot once.
    pub(crate) fn a11y_text_set(&mut self) {
        self.a11y_dirty = true;
    }
}

#[derive(Clone, Copy, Debug)]
struct Index(usize);

/// A published date Stepper and the epoch day its value was formatted from. The
/// locale revision is in the cache key, so a locale change rebuilds instead.
#[derive(Clone, Copy, Debug)]
struct DateValue {
    index: Index,
    day: i32,
}

/// Date Stepper `id`'s live value as an epoch day; `None` for any other node. Core
/// keeps a date value integral and in the civil range.
fn date_day(tree: &Tree, id: NodeId) -> Option<i32> {
    match tree.get(id)?.kind() {
        dekto_core::NodeKind::Element(dekto_core::Kind::Stepper(stepper))
            if stepper.date.is_some() =>
        {
            let value = stepper.state.value();
            debug_assert!(
                value.fract() == 0.0
                    && (f64::from(dekto_core::MIN_DAY)..=f64::from(dekto_core::MAX_DAY))
                        .contains(&value)
            );
            #[expect(
                clippy::cast_possible_truncation,
                reason = "integral and within the civil range, so the cast is exact"
            )]
            Some(value as i32)
        }
        _ => None,
    }
}

/// One step of the snapshot walk.
enum Work {
    Realized(Realized),
    /// A list row without layout.
    Estimated(lists::EstimatedRow),
    Placeholder(lists::PlaceholderRow),
    /// A split divider, which has no core node.
    Divider(dividers::DividerRow),
}

/// A node with derived state, queued under its published ancestor.
#[derive(Clone, Copy)]
struct Realized {
    slot: Slot,
    parent: Option<Index>,
    /// The origin its placement is relative to, in device pixels.
    origin: Origin,
    /// Whether some ancestor scrolls, so the node can be revealed.
    scrolled: bool,
    /// Its one-based position when it is a direct list row.
    row: Option<lists::RowSemantics>,
    clip: Option<Bounds<Pixels>>,
    ancestor_clip: Bounds<Pixels>,
    /// Current padding-box clipping for native arrow bounds, independent of last paint.
    native_clip: Bounds<Pixels>,
    placement: Option<super::layout::Placement>,
}

#[derive(Clone)]
struct Entry {
    /// The core node: the list of a placeholder, the split of a divider.
    id: NodeId,
    /// The identity actions resolve; `Node(id)` for every core node.
    target: actions::ActionTarget,
    node: Node,
    actions: actions::Actions,
    parent: Option<Index>,
    children: Vec<Index>,
}

impl Entry {
    fn target(&self) -> actions::ActionTarget {
        self.target
    }
}

/// Entries can only be appended under an earlier entry (or the host). Each append
/// creates exactly one incoming edge, so cycles, orphans and multiple parents cannot
/// be expressed. Indices never escape the private builder.
#[derive(Clone, Default)]
struct Snapshot {
    table_names: lists::TableNames,
    entries: Vec<Entry>,
    roots: Vec<Index>,
    focus: Option<Index>,
    /// Entries that publish a Slider or numeric Stepper value, refreshed in place after a
    /// native value change. A walk also queues date Steppers here; `publish_dates`
    /// moves them to `dates` when the walk ends.
    native_values: Vec<Index>,
    /// Date Stepper entries and the epoch day each one's long date speaks, refreshed
    /// in place the same way, and only when the day moved.
    dates: Vec<DateValue>,
    /// Split divider entries, whose values are refreshed in place the same way.
    dividers: Vec<Index>,
    /// The surface bounds, in logical points, that popover layers are placed in, as
    /// paint places them in the window.
    viewport: Bounds<Pixels>,
    /// The popover layers this walk placed, moved into the cache after the build.
    popovers: Vec<popovers::PlacedPopover>,
    /// The shown combobox popup, `None` without one; see [`ComboboxLink`].
    combobox: Option<ComboboxLink>,
    // Debug-only: backs the uniqueness assertion without a per-node insert in release.
    #[cfg(debug_assertions)]
    identities: HashSet<actions::ActionTarget>,
}

impl Snapshot {
    fn append(
        &mut self,
        id: NodeId,
        node: Node,
        actions: actions::Actions,
        parent: Option<Index>,
    ) -> Index {
        #[cfg(debug_assertions)]
        {
            let fresh = self.identities.insert(actions::ActionTarget::Node(id));
            debug_assert!(fresh, "retained traversal visits each identity once");
        }
        let index = Index(self.entries.len());
        if let Some(link) = &mut self.combobox {
            link.record(id, index);
        }
        self.entries.push(Entry {
            id,
            target: actions::ActionTarget::Node(id),
            node,
            actions,
            parent,
            children: Vec::new(),
        });
        if let Some(parent) = parent {
            debug_assert!(parent.0 < index.0, "parents precede children");
            self.entry_mut(parent).children.push(index);
        } else {
            self.roots.push(index);
        }
        index
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "an `Index` is issued by `append` and only names an already inserted entry"
    )]
    fn entry_mut(&mut self, index: Index) -> &mut Entry {
        debug_assert!(index.0 < self.entries.len());
        &mut self.entries[index.0]
    }

    /// Whether every published numeric control is still a live numeric control in `tree`,
    /// and every published date field a live date field, so `refresh_native_values` can
    /// rewrite them in place.
    fn native_values_live(&self, tree: &Tree) -> bool {
        self.native_values.iter().all(|index| {
            self.entries.get(index.0).is_some_and(|entry| {
                tree.slider_state(entry.id).is_some()
                    || (tree.stepper_state(entry.id).is_some()
                        && date_day(tree, entry.id).is_none())
            })
        }) && self.dates.iter().all(|date| {
            self.entries
                .get(date.index.0)
                .is_some_and(|entry| date_day(tree, entry.id).is_some())
        })
    }

    /// Ends a walk: moves the date Steppers it queued from `native_values` to `dates`
    /// and gives each its long date. O(published Sliders and Steppers).
    fn publish_dates(&mut self, tree: &Tree, fields: &super::date_field::DateFields) {
        let Self {
            entries,
            native_values,
            dates,
            ..
        } = self;
        native_values.retain(|index| {
            let Some(entry) = entries.get_mut(index.0) else {
                unreachable!("numeric indices are issued by append");
            };
            let Some(day) = date_day(tree, entry.id) else {
                return true;
            };
            entry.node.set_value(fields.spoken(entry.id, day));
            dates.push(DateValue { index: *index, day });
            false
        });
    }

    /// Rewrites every published numeric control's numeric value, and every date
    /// field's long date whose day moved, from core. Callers first check
    /// `native_values_live`; a snapshot that fails it is rebuilt instead.
    fn refresh_native_values(&mut self, tree: &Tree, fields: &super::date_field::DateFields) {
        let Self {
            entries,
            native_values,
            dates,
            ..
        } = self;
        for date in dates.iter_mut() {
            let Some(entry) = entries.get_mut(date.index.0) else {
                unreachable!("date indices are issued by append");
            };
            let Some(day) = date_day(tree, entry.id) else {
                unreachable!("checked by native_values_live before every refresh");
            };
            if day != date.day {
                entry.node.set_value(fields.spoken(entry.id, day));
                date.day = day;
            }
        }
        for index in native_values.iter() {
            let Some(entry) = entries.get_mut(index.0) else {
                unreachable!("numeric indices are issued by append");
            };
            let value = tree
                .slider_state(entry.id)
                .map(dekto_core::SliderState::value)
                .or_else(|| {
                    tree.stepper_state(entry.id)
                        .map(dekto_core::StepperState::value)
                });
            let Some(value) = value else {
                unreachable!("checked by native_values_live before every refresh");
            };
            entry.node.set_numeric_value(value);
        }
    }

    fn build(tree: &Tree, renderer: &Renderer, bounds: Bounds<Pixels>, scale: f32) -> Self {
        let mut snapshot = Self {
            viewport: bounds,
            combobox: renderer.combobox_shown().map(|popup| ComboboxLink {
                input: popup.input,
                list: popup.list,
                input_entry: None,
                list_entry: None,
            }),
            ..Self::default()
        };
        let origin = Origin {
            x: f32::from(bounds.origin.x) * scale,
            y: f32::from(bounds.origin.y) * scale,
        };
        let focused_rows = lists::focused_rows(tree, renderer);
        let mut pending = vec![Work::Realized(Realized {
            slot: renderer.root,
            parent: None,
            origin,
            scrolled: false,
            row: None,
            clip: None,
            ancestor_clip: bounds,
            native_clip: bounds,
            placement: None,
        })];
        while let Some(work) = pending.pop() {
            match work {
                Work::Realized(node) => {
                    snapshot.realized(tree, renderer, node, &focused_rows, scale, &mut pending);
                }
                Work::Placeholder(row) => snapshot.placeholder(row, scale),
                Work::Divider(row) => snapshot.divider(row, scale),
                Work::Estimated(row) => {
                    snapshot.estimated(tree, renderer, row, &focused_rows, scale);
                }
            }
        }
        snapshot.preserve_scroll_focus(tree);
        snapshot.publish_dates(tree, &renderer.date_fields);
        snapshot
    }

    /// A clip can filter out an off-screen ancestor of focus, even though focus itself
    /// survives. Waive only scroll-container clips on the published focus path; hidden
    /// or transparent focus targets do not waive anything. This costs the focus depth.
    fn preserve_scroll_focus(&mut self, tree: &Tree) {
        let mut current = self.focus;
        while let Some(index) = current {
            let entry = self.entry_mut(index);
            let core = tree
                .get(entry.id)
                .unwrap_or_else(|| unreachable!("published nodes are live"));
            if props(core).is_some_and(|props| {
                props.scroll != dekto_core::Scroll::None && props.list.is_none()
            }) {
                entry.node.clear_clips_children();
            }
            current = entry.parent;
        }
    }

    /// Publishes `work`'s node unless it is hidden or transparent, and queues its
    /// children: a list's published rows, or a node's realized children.
    fn realized(
        &mut self,
        tree: &Tree,
        renderer: &Renderer,
        work: Realized,
        focused_rows: &[(NodeId, NodeId)],
        scale: f32,
        pending: &mut Vec<Work>,
    ) {
        let Realized {
            slot,
            parent,
            origin,
            scrolled,
            row,
            clip,
            ..
        } = work;
        let state = renderer.nodes.get(slot);
        if state.hidden {
            return;
        }
        let core = tree
            .get(state.id)
            .unwrap_or_else(|| unreachable!("retained nodes name live core nodes"));
        let (absolute, layout_bounds) = origin.place(
            work.placement.unwrap_or_else(|| renderer.placement(slot)),
            scale,
        );
        let bounds = clip.map_or(layout_bounds, |clip| layout_bounds.intersect(&clip));
        let ancestor_clip = descendant_clip(state, bounds, work.ancestor_clip);
        let list = renderer.is_list(slot);
        let child_origin = scrolled_origin(state, absolute, list, scale);
        let properties = props(core);
        let declaration = properties.and_then(|props| props.accessibility.as_deref());
        // A hidden subtree, the focused node included, is skipped whole, so no
        // descendant can re-parent out of it.
        if declaration.is_some_and(|declaration| declaration.hidden) {
            return;
        }
        let (selection, focused_row) = lists::list_focus(tree, renderer, slot, list, focused_rows);
        let rows = list.then(|| lists::published_rows(tree, renderer, slot, focused_row));
        let clips = state.clips
            && !rows
                .as_ref()
                .is_some_and(|rows| lists::publishes_focus(rows, focused_row));
        let semantic = realized_semantic(tree, renderer, state, core, list, row);
        let parent = if let Some(mut node) = semantic {
            // A popover blocks like a modal but is not one: a menu is not a dialog, and
            // a `"tab"` popover is a non-modal dialog (design §5.8). A sheet is a modal
            // dialog, whatever role it declares.
            if properties.is_some_and(|props| {
                matches!(
                    props.layer.as_deref(),
                    Some(dekto_core::Layer::Modal(_) | dekto_core::Layer::Sheet(_))
                )
            }) {
                node.set_modal();
            }
            self.table_names
                .publish(tree, renderer, core, row.is_some(), &mut node);
            input_semantics(&mut node, core, renderer);
            node.set_bounds(presented_bounds(tree, renderer, core, bounds, work, scale));
            if clips {
                node.set_clips_children();
            }
            lists::set_semantics(&mut node, rows.as_ref(), properties, row);
            let (actions, numeric) = realized_actions(&mut node, core, state, scrolled, row);
            let index = self.append(state.id, node, actions, parent);
            if numeric {
                self.native_values.push(index);
            }
            // The list is queued before its rows, so a focused list's cursor row
            // replaces it as the focus.
            if renderer.focus.target == Some(state.id)
                || row.is_some_and(lists::RowSemantics::active)
            {
                self.focus = Some(index);
            }
            Some(index)
        } else {
            parent
        };
        let scrolled = scrolled || state.scroll.is_some();
        if let Some(rows) = rows {
            lists::queue_rows(
                tree,
                renderer,
                slot,
                rows,
                parent,
                child_origin,
                ancestor_clip,
                native_clip(renderer, state, layout_bounds, work, scale),
                clip,
                selection,
                scale,
                pending,
            );
        } else {
            let children = Realized {
                parent,
                origin: child_origin,
                scrolled,
                row: None,
                placement: None,
                ancestor_clip,
                native_clip: native_clip(renderer, state, layout_bounds, work, scale),
                ..work
            };
            if dividers::prepared(renderer, slot) {
                Self::queue_split(tree, renderer, children, absolute, scale, pending);
            } else {
                self.queue_children(renderer, children, scale, pending);
            }
        }
    }

    fn publication(
        &self,
        mut map: impl FnMut(actions::ActionTarget) -> accesskit::NodeId,
    ) -> (Publication, Vec<accesskit::NodeId>, Option<Controls>) {
        debug_assert_eq!(
            self.roots.len()
                + self
                    .entries
                    .iter()
                    .map(|entry| entry.children.len())
                    .sum::<usize>(),
            self.entries.len(),
            "every entry has exactly one incoming edge"
        );
        let ids: Vec<_> = self
            .entries
            .iter()
            .map(|entry| map(entry.target()))
            .collect();
        #[expect(
            clippy::indexing_slicing,
            reason = "the index space is created only by `append`, in lockstep with ids"
        )]
        let resolve = |index: Index| ids[index.0];
        let roots = self.roots.iter().copied().map(resolve).collect();
        let focus = self.focus.map(resolve);
        let controls = self.combobox.and_then(|link| {
            Some(Controls {
                input: link.input_entry?,
                list: resolve(link.list_entry?),
            })
        });
        let targets = self
            .entries
            .iter()
            .zip(&ids)
            .map(|(entry, &node)| actions::Target {
                node,
                id: entry.target(),
                actions: entry.actions,
            })
            .collect();
        (
            Publication {
                nodes: Vec::new(),
                roots,
                focus,
                targets,
                #[cfg(any(test, feature = "test-support"))]
                node_clones: 0,
            },
            ids,
            controls,
        )
    }

    fn publish(self, map: impl FnMut(actions::ActionTarget) -> accesskit::NodeId) -> Publication {
        let (mut publication, ids, controls) = self.publication(map);
        #[expect(
            clippy::indexing_slicing,
            reason = "`append` creates both index spaces in lockstep; no external indices enter"
        )]
        let resolve = |index: Index| ids[index.0];
        publication.nodes = self
            .entries
            .into_iter()
            .zip(&ids)
            .enumerate()
            .map(|(position, (mut entry, &id))| {
                entry
                    .node
                    .set_children(entry.children.into_iter().map(resolve).collect::<Vec<_>>());
                Controls::apply(controls, Index(position), &mut entry.node);
                (id, entry.node)
            })
            .collect();
        publication
    }

    fn publish_cached(
        &self,
        map: impl FnMut(actions::ActionTarget) -> accesskit::NodeId,
    ) -> Publication {
        let (mut publication, ids, controls) = self.publication(map);
        #[expect(
            clippy::indexing_slicing,
            reason = "`append` creates both index spaces in lockstep; no external indices enter"
        )]
        let resolve = |index: Index| ids[index.0];
        publication.nodes = self
            .entries
            .iter()
            .zip(&ids)
            .enumerate()
            .map(|(position, (entry, &id))| {
                #[cfg(any(test, feature = "test-support"))]
                {
                    publication.node_clones += 1;
                }
                let mut node = entry.node.clone();
                node.set_children(
                    entry
                        .children
                        .iter()
                        .copied()
                        .map(resolve)
                        .collect::<Vec<_>>(),
                );
                Controls::apply(controls, Index(position), &mut node);
                (id, node)
            })
            .collect();
        publication
    }
}

/// Input editability and placeholder are independent of its live value and name. A
/// `combobox` input also publishes its popup: `has_popup` is a list box, and
/// `expanded` is whether its popup is shown, which is only ever the focused input's
/// (`Renderer::combobox_shown`). Both are native and override a declared `expanded`;
/// they follow the link, not the published role, so a declared role keeps them. A
/// secure input drops a declared `checked`, which macOS would answer as its value.
/// Inputs without the link pay one `Option` check.
fn input_semantics(node: &mut Node, core: dekto_core::NodeRef<'_>, renderer: &Renderer) {
    if let dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input)) = core.kind() {
        if !input.editable {
            node.set_read_only();
        }
        if !input.placeholder.is_empty() {
            node.set_placeholder(input.placeholder.clone());
        }
        if input.secure {
            node.clear_toggled();
        }
        if input.combobox.is_some() {
            test_count!(COMBOBOX_INPUTS);
            node.set_has_popup(accesskit::HasPopup::Listbox);
            node.set_expanded(
                renderer
                    .combobox_shown()
                    .is_some_and(|popup| popup.input == core.id()),
            );
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Combobox inputs whose semantics a snapshot built, for the no-combobox cost test.
    static COMBOBOX_INPUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The focused combobox input's shown popup, and the entries a walk published for its
/// input and list, recorded by `append`, which every core node identity passes through
/// once. `controls` names the list only when both are published, so it never
/// names a node the tree does not hold (the consumer unwraps every `controls` id).
#[derive(Clone, Copy)]
struct ComboboxLink {
    input: NodeId,
    list: NodeId,
    input_entry: Option<Index>,
    list_entry: Option<Index>,
}

impl ComboboxLink {
    fn record(&mut self, id: NodeId, index: Index) {
        if id == self.input {
            self.input_entry = Some(index);
        } else if id == self.list {
            self.list_entry = Some(index);
        }
    }
}

/// Lists already include their offset in row placement; ordinary scrollers do not.
fn scrolled_origin(state: &super::NodeState, absolute: Origin, list: bool, scale: f32) -> Origin {
    state.scroll.as_deref().map_or(absolute, |scroll| {
        if list {
            // Row placements already carry the list's offset.
            absolute
        } else {
            absolute.scrolled(scroll.drawing_offset(), scale)
        }
    })
}

/// Constructs semantics separately from traversal, so row roles share the ordinary declaration policy.
fn realized_semantic(
    tree: &Tree,
    renderer: &Renderer,
    state: &super::NodeState,
    core: dekto_core::NodeRef<'_>,
    list: bool,
    row: Option<lists::RowSemantics>,
) -> Option<Node> {
    let properties = props(core);
    let declaration = properties.and_then(|props| props.accessibility.as_deref());
    let row = row.map(|row| row.role);
    semantic_role(tree, core, properties, list, row, state.clips).map_or_else(
        // A declared `none` drops the node's semantics but not its clip: without
        // the boundary, scrolled-out descendants would pass common_filter. Keyed
        // on the node's own clip, not the focus waiver, so focus never re-parents
        // a list's rows.
        || {
            // Indicators are leaves, so retaining their clip cannot protect descendants.
            (state.clips && !matches!(Shape::of_node(core), Shape::Indicator { .. }))
                .then(|| Node::new(Role::Group))
        },
        |role| {
            let text = realized_text(tree, state);
            let summary = text
                .is_none()
                .then(|| derived_name(tree, renderer, core, role, declaration))
                .flatten();
            let text = text
                .or_else(|| summary.as_deref().map(NodeText::Content))
                .or_else(|| {
                    has_content(tree, renderer, core, role, declaration)
                        .then_some(NodeText::Descendants)
                });
            Some(describe(role, text, declaration, Shape::of_node(core)))
        },
    )
}

impl Snapshot {
    /// Queues `work`'s realized children. Under the root, while a layer blocks, only
    /// the topmost blocking layer and the layers after it are queued (core order among
    /// layers is their paint order), so neither the page nor a dialog under an open
    /// menu is published. Root popover layers, and every sheet that can be published
    /// (an open one is blocking, so this path runs), go through `queue_layer`, which
    /// places them. Every other child list keeps the plain walk.
    fn queue_children(
        &mut self,
        renderer: &Renderer,
        work: Realized,
        scale: f32,
        pending: &mut Vec<Work>,
    ) {
        let children = &renderer.nodes.get(work.slot).children;
        let root = work.slot == renderer.root;
        if !root
            || (renderer.layers.topmost_blocking.is_none() && renderer.layers.popovers.is_empty())
        {
            // These links contain only realized nodes, including when there are no layers.
            pending.extend(
                children
                    .iter()
                    .rev()
                    .map(|&slot| Work::Realized(Realized { slot, ..work })),
            );
            return;
        }
        let start = renderer.layers.topmost_blocking.map_or(0, |topmost| {
            children
                .iter()
                .position(|&child| renderer.nodes.get(child).id == topmost)
                .unwrap_or_else(|| {
                    unreachable!("the topmost blocking layer is a realized root child")
                })
        });
        for &child in children.iter().skip(start).rev() {
            let layer = renderer
                .layers
                .open
                .contains_key(&renderer.nodes.get(child).id);
            if layer {
                self.queue_layer(renderer, child, work, scale, pending);
            } else if renderer.layers.topmost_blocking.is_none() {
                pending.push(Work::Realized(Realized {
                    slot: child,
                    ..work
                }));
            }
        }
    }
}

/// Ordinary semantic descendants preserve the existing border-box clip policy.
fn descendant_clip(
    state: &super::NodeState,
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
) -> Bounds<Pixels> {
    if state.clips {
        clip.intersect(&bounds)
    } else {
        clip
    }
}

/// Arrow hit testing clips at ancestor padding boxes, including the surface root.
fn native_clip(
    renderer: &Renderer,
    state: &super::NodeState,
    bounds: Bounds<Pixels>,
    work: Realized,
    scale: f32,
) -> Bounds<Pixels> {
    if state.clips || work.slot == renderer.root {
        work.native_clip.intersect(&super::paint::padding_box(
            bounds,
            renderer.layout.border(state.layout),
            scale,
        ))
    } else {
        work.native_clip
    }
}

/// Prepaint must not reuse a previous frame's bounds after layout or scrolling.
fn presented_bounds(
    tree: &Tree,
    renderer: &Renderer,
    core: dekto_core::NodeRef<'_>,
    bounds: Bounds<Pixels>,
    work: Realized,
    scale: f32,
) -> accesskit::Rect {
    // A numeric Stepper is all arrows and publishes their clipped box; a date field's
    // `stepper_geometry` is only its arrow face, so it publishes its whole box.
    let bounds = if matches!(
        core.kind(),
        dekto_core::NodeKind::Element(dekto_core::Kind::Stepper(stepper)) if stepper.date.is_none()
    ) {
        let current = bounds.intersect(&work.native_clip);
        if !renderer.a11y_dirty && renderer.painted_bounds(core.id()) == Some(bounds) {
            renderer
                .stepper_geometry(tree, core.id())
                .map_or(current, |(bounds, _)| bounds)
        } else {
            current
        }
    } else {
        bounds
    };
    physical_bounds(bounds, scale)
}

/// Advertises on `node` the actions realized `core` serves, adding native numeric
/// semantics, a selecting Click on an item row of a selectable list and Expand and
/// Collapse on an expandable outline row (`row`'s semantics; `None` off a row).
/// Returns the actions and whether `core` owns a native numeric value.
fn realized_actions(
    node: &mut Node,
    core: dekto_core::NodeRef<'_>,
    state: &super::NodeState,
    scrolled: bool,
    row: Option<lists::RowSemantics>,
) -> (actions::Actions, bool) {
    let actions = actions::Actions::of(
        matches!(state.content, Content::Input(_)),
        props(core),
        super::focus::can_focus(core),
        scrolled,
    )
    .selects(row.is_some_and(|row| row.selection.is_some()))
    .discloses(row.is_some_and(lists::RowSemantics::discloses));
    shared_semantics(node, core, actions)
}

/// Shares focus-group orientation, numeric semantics and action policy between realized
/// and estimated nodes. Returns whether `core` owns a native value: a Slider's, a numeric
/// Stepper's or a date Stepper's.
fn shared_semantics(
    node: &mut Node,
    core: dekto_core::NodeRef<'_>,
    mut actions: actions::Actions,
) -> (actions::Actions, bool) {
    group_orientation(node, core);
    let slider = match core.kind() {
        dekto_core::NodeKind::Element(dekto_core::Kind::Slider(slider)) => Some(slider),
        _ => None,
    };
    if let Some(slider) = slider {
        slider_semantics(node, slider);
        actions = actions.on_slider(slider);
    }
    let stepper = match core.kind() {
        dekto_core::NodeKind::Element(dekto_core::Kind::Stepper(stepper)) => Some(stepper),
        _ => None,
    };
    if let dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input)) = core.kind() {
        actions = actions.on_input(input);
    }
    if let Some(stepper) = stepper {
        node.clear_value();
        if let Some(label) = props(core)
            .and_then(|props| props.accessibility.as_deref())
            .and_then(|declaration| declaration.label.as_ref())
        {
            node.set_label(label.as_str());
        }
        // A date field's epoch days mean nothing to a listener: its value is the long
        // date `Snapshot::publish_dates` writes once the walk ends, as an estimated row
        // reaches this function without the renderer's locale.
        if stepper.date.is_none() {
            node.set_numeric_value(stepper.state.value());
            node.set_min_numeric_value(stepper.min);
            node.set_max_numeric_value(stepper.max);
            node.set_numeric_value_step(stepper.step);
        }
        if stepper.disabled {
            node.set_disabled();
        }
        actions = actions.on_stepper(stepper);
    }
    actions.advertise(node);
    (actions, slider.is_some() || stepper.is_some())
}

/// Publishes a focus group's declared axis; `both` publishes none. Estimated list rows and
/// realized nodes must expose the same group declaration.
fn group_orientation(node: &mut Node, core: dekto_core::NodeRef<'_>) {
    if let Some(group) = props(core)
        .filter(|props| {
            // A declared `none` keeps only a clip boundary, with no semantics.
            props
                .accessibility
                .as_deref()
                .and_then(|declaration| declaration.role)
                != Some(AccessibilityRole::None)
        })
        .and_then(|props| props.focus_group)
    {
        match group.orientation() {
            dekto_core::FocusGroupOrientation::Horizontal => {
                node.set_orientation(accesskit::Orientation::Horizontal);
            }
            dekto_core::FocusGroupOrientation::Vertical => {
                node.set_orientation(accesskit::Orientation::Vertical);
            }
            dekto_core::FocusGroupOrientation::Both => {}
        }
    }
}

/// A Slider's range, step, page jump, orientation and live value, and `disabled` from
/// its native prop. The step is published only for a stepped slider: a continuous one
/// moves by 1% of its range, which is not a value grid.
fn slider_semantics(node: &mut Node, slider: &dekto_core::SliderProps) {
    node.set_numeric_value(slider.state.value());
    node.set_min_numeric_value(slider.min);
    node.set_max_numeric_value(slider.max);
    if slider.step > 0.0 {
        node.set_numeric_value_step(slider.step);
    }
    node.set_numeric_value_jump(super::slider::page_step(slider));
    node.set_orientation(accesskit::Orientation::Horizontal);
    if slider.disabled {
        node.set_disabled();
    }
}

/// The role a realized node publishes, or `None` for a transparent one. A secure input
/// is always a `PasswordInput`, whatever role it declares, `none` included: only that
/// role is a macOS `AXSecureTextField` (PWD-1). Otherwise a declared role wins (a
/// declared `textbox` on a multiline input publishes as one), then the role `row` its
/// list gives a row: an item, an outline's `TreeItem`, a section's heading or group.
/// Otherwise a modal layer is a `Dialog`, a `"menu"` popover a `Menu`, a `"tab"` popover
/// a `Dialog` (published without the modal flag), a passive (`"none"`) popover the role
/// of the View it is, an outline list a `Tree` (macOS `AXOutline`), any other list that
/// declares `selection` a `ListBox` (macOS `AXList`, whose rows and selected rows the
/// adapter answers) and any other list a `List`, a multiline input its own role, a
/// single-line input with a `combobox` link an `EditableComboBox` (macOS `AXComboBox`,
/// still a text input), and anything else takes its implicit role.
fn semantic_role(
    tree: &Tree,
    core: dekto_core::NodeRef<'_>,
    properties: Option<&Props>,
    list: bool,
    row: Option<Role>,
    clips: bool,
) -> Option<Role> {
    if is_secure(tree, core.id()) {
        return Some(Role::PasswordInput);
    }
    let declaration = properties.and_then(|props| props.accessibility.as_deref());
    let layer = properties
        .and_then(|props| props.layer.as_deref())
        .and_then(|layer| match layer {
            dekto_core::Layer::Popover(popover) => match popover.navigation {
                dekto_core::PopoverNavigation::Menu => Some(Role::Menu),
                dekto_core::PopoverNavigation::Tab => Some(Role::Dialog),
                // A passive popup leaves the page in charge, as AppKit's combobox list
                // is no dialog; it is an ordinary View.
                dekto_core::PopoverNavigation::None => None,
            },
            dekto_core::Layer::Modal(_) | dekto_core::Layer::Sheet(_) => Some(Role::Dialog),
        });
    match declaration.and_then(|declaration| declaration.role) {
        Some(AccessibilityRole::TextBox) if is_multiline_input(core) => {
            Some(Role::MultilineTextInput)
        }
        Some(declared) => declared_role(declared),
        None if row.is_some() => row,
        None if layer.is_some() => layer,
        None if list => Some(lists::list_role(properties)),
        None if is_multiline_input(core) => Some(Role::MultilineTextInput),
        None if is_combobox_input(core) => Some(Role::EditableComboBox),
        None => implicit_role(Shape::of_node(core), properties, declaration, clips),
    }
}

fn is_multiline_input(node: dekto_core::NodeRef<'_>) -> bool {
    matches!(node.kind(), dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input)) if input.multiline.is_some())
}

fn is_combobox_input(node: dekto_core::NodeRef<'_>) -> bool {
    matches!(node.kind(), dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input)) if input.combobox.is_some())
}

/// The published role of a declared role; `None` (the `none` role) is transparent.
fn declared_role(role: AccessibilityRole) -> Option<Role> {
    Some(match role {
        AccessibilityRole::None => return None,
        AccessibilityRole::Button => Role::Button,
        AccessibilityRole::Link => Role::Link,
        AccessibilityRole::Text => Role::Label,
        AccessibilityRole::Header => Role::Heading,
        AccessibilityRole::Image => Role::Image,
        AccessibilityRole::CheckBox => Role::CheckBox,
        AccessibilityRole::Switch => Role::Switch,
        AccessibilityRole::Radio => Role::RadioButton,
        AccessibilityRole::RadioGroup => Role::RadioGroup,
        AccessibilityRole::Tab => Role::Tab,
        AccessibilityRole::TabList => Role::TabList,
        AccessibilityRole::TabPanel => Role::TabPanel,
        AccessibilityRole::List => Role::List,
        AccessibilityRole::Menu => Role::Menu,
        AccessibilityRole::MenuItem => Role::MenuItem,
        AccessibilityRole::MenuItemCheckBox => Role::MenuItemCheckBox,
        AccessibilityRole::MenuItemRadio => Role::MenuItemRadio,
        AccessibilityRole::Toolbar => Role::Toolbar,
        AccessibilityRole::Alert => Role::Alert,
        AccessibilityRole::TextBox => Role::TextInput,
        AccessibilityRole::SearchBox => Role::SearchInput,
        AccessibilityRole::Dialog => Role::Dialog,
        AccessibilityRole::AlertDialog => Role::AlertDialog,
        AccessibilityRole::ComboBox => Role::ComboBox,
        AccessibilityRole::ProgressBar => Role::ProgressIndicator,
        AccessibilityRole::Grid => Role::Grid,
    })
}

/// The kind of content a node holds, whether or not it has derived state.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Root,
    View,
    Paragraph,
    Input,
    Image,
    Slider,
    /// A Stepper; `date` for a date field, fixed at creation.
    Stepper {
        date: bool,
    },
    Indicator {
        animating: bool,
    },
}

impl Shape {
    /// The shape of a node that owns layout when realized: never raw or inline text.
    fn of_node(node: dekto_core::NodeRef<'_>) -> Self {
        match node.kind() {
            dekto_core::NodeKind::Root => Self::Root,
            dekto_core::NodeKind::Element(dekto_core::Kind::View(_)) => Self::View,
            dekto_core::NodeKind::Element(dekto_core::Kind::Stepper(stepper)) => Self::Stepper {
                date: stepper.date.is_some(),
            },
            dekto_core::NodeKind::Element(dekto_core::Kind::Slider(_)) => Self::Slider,
            dekto_core::NodeKind::Element(dekto_core::Kind::ActivityIndicator(indicator)) => {
                Self::Indicator {
                    animating: indicator.animating,
                }
            }
            dekto_core::NodeKind::Element(dekto_core::Kind::Text(_)) => Self::Paragraph,
            dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(_)) => Self::Input,
            dekto_core::NodeKind::Element(dekto_core::Kind::Image(_)) => Self::Image,
            dekto_core::NodeKind::Element(dekto_core::Kind::Raw(_)) => {
                unreachable!("raw text owns no layout")
            }
        }
    }
}

/// The role a node gets without a declared one; `None` leaves it transparent.
fn implicit_role(
    shape: Shape,
    properties: Option<&Props>,
    declaration: Option<&Accessibility>,
    clips: bool,
) -> Option<Role> {
    let press = properties.is_some_and(|props| props.press);
    let focusable = properties.is_some_and(|props| props.focusable.takes_focus());
    let labelled = declaration.is_some_and(|declaration| declaration.label.is_some());
    let described = declaration
        .is_some_and(|declaration| declaration.hint.is_some() || declaration.tooltip.is_some());
    let tooltip = declaration.is_some_and(|declaration| declaration.tooltip.is_some());
    match shape {
        Shape::Indicator { animating: true } => Some(Role::ProgressIndicator),
        // A stopped arc is absent, but an explicit name still conveys author intent.
        Shape::Indicator { animating: false } if labelled => Some(Role::Group),
        Shape::Paragraph => Some(Role::Label),
        Shape::Input => Some(Role::TextInput),
        Shape::Slider => Some(Role::Slider),
        Shape::Stepper { date: false } => Some(Role::SpinButton),
        // macOS AXDateField. Without TextRun children it publishes a plain string value.
        Shape::Stepper { date: true } => Some(Role::DateInput),
        Shape::View | Shape::Image if press => Some(Role::Button),
        // A labelled picture is content even when nothing interacts with it, and so is
        // one with a tooltip, which names it as a `title` names an HTML image.
        Shape::Image if labelled || tooltip => Some(Role::Image),
        Shape::View | Shape::Image if focusable => Some(Role::Group),
        // An author who names or describes a container means it to be read; a silent
        // drop would waste the declaration. A tooltip describes it too.
        // A live region must survive flattening even before it has announcement text.
        Shape::View
            if labelled
                || described
                || declaration.is_some_and(|declaration| declaration.live.is_some()) =>
        {
            Some(Role::Group)
        }
        // common_filter skips GenericContainer parents, so even a purely structural
        // clip needs a Group to retain its clipping boundary.
        Shape::View | Shape::Image if clips => Some(Role::Group),
        Shape::Indicator { animating: false } | Shape::Root | Shape::View | Shape::Image => None,
    }
}

/// The text a node publishes besides its declared label.
#[derive(Clone, Copy)]
enum NodeText<'a> {
    /// What a paragraph reads, or a summary of an unrealized subtree: the name, or
    /// the value of a Label.
    Content(&'a str),
    /// A text field's live value.
    Value(&'a str),
    /// Content its published descendants carry: the consumer names a button-like
    /// role from it, and reads it with any other. The node publishes no text itself.
    Descendants,
}

/// The text `TextInput` `id` publishes: its live text, or nothing for a secure input, so
/// neither the text nor its length reaches a value or a name (PWD-1). Every reader of
/// an input's text for the accessibility tree goes through here.
fn published_text(tree: &Tree, id: NodeId) -> &str {
    if is_secure(tree, id) {
        return "";
    }
    tree.edit_state(id)
        .unwrap_or_else(|| unreachable!("a TextInput owns edit state"))
        .text()
}

/// The text of a realized node.
fn realized_text<'a>(tree: &'a Tree, state: &'a super::NodeState) -> Option<NodeText<'a>> {
    // The paragraph's text is cached by its derived state and re-read only when
    // its inline content changes, so publishing it costs one copy and no walk.
    match &state.content {
        Content::Paragraph(paragraph) => Some(NodeText::Content(paragraph.content())),
        Content::Input(_) => Some(NodeText::Value(published_text(tree, state.id))),
        Content::Root | Content::View | Content::Image(_) => None,
    }
}

/// Whether realized `node`, which has no text of its own and no derived name, has
/// content that names or titles it, asked only when the answer decides whether its
/// tooltip is its name: for an unlabelled node with a tooltip whose role is not Label.
/// The test is the heading's content-only summary (nested controls skipped, bounded
/// by `lists::summary`'s caps), cached per tree revision, so only published nodes
/// with a tooltip pay for it, once per batch.
fn has_content(
    tree: &Tree,
    renderer: &Renderer,
    node: dekto_core::NodeRef<'_>,
    role: Role,
    declaration: Option<&Accessibility>,
) -> bool {
    let asks = declaration
        .is_some_and(|declaration| declaration.label.is_none() && declaration.tooltip.is_some());
    asks && role != Role::Label && !renderer.a11y_cache.content_name(tree, node).is_empty()
}

/// The name an unlabelled Switch or Heading derives from its subtree, or `None` for
/// any other node and for a declared label, which always wins. The AccessKit consumer
/// names only buttons, checkboxes, links, menu items and radio buttons from their
/// descendants, and macOS reads `AXTitle` from that name, so a Switch or a header
/// whose text is its child would otherwise publish no name. A Switch reads its whole
/// subtree, as a row does; a Heading reads only its content (`lists::Scope::Content`),
/// cached per tree revision. Both are bounded by `lists::summary`'s node and byte caps.
fn derived_name(
    tree: &Tree,
    renderer: &Renderer,
    node: dekto_core::NodeRef<'_>,
    role: Role,
    declaration: Option<&Accessibility>,
) -> Option<String> {
    if declaration.is_some_and(|declaration| declaration.label.is_some()) {
        return None;
    }
    match role {
        Role::Switch => Some(lists::summary(tree, node, lists::Scope::Subtree)),
        Role::Heading => Some(renderer.a11y_cache.content_name(tree, node)),
        _ => None,
    }
}

/// A published node of `role` carrying the node's text and declared semantics.
///
/// A declared tooltip follows the accname `title` fallback: it names a node that
/// has no declared label, is not a Label (whose visible text is its value) and has
/// no content (`text` is absent, an empty summary or a field's value). Any other
/// node gets it as its description unless a hint is declared, which wins. macOS
/// reads the name as `AXTitle` and the description as `AXHelp`.
fn describe(
    role: Role,
    text: Option<NodeText<'_>>,
    declaration: Option<&Accessibility>,
    shape: Shape,
) -> Node {
    let mut node = Node::new(role);
    // AccessKit otherwise inherits a parent's live priority; the wire's absence is off.
    node.set_live(match declaration.and_then(|declaration| declaration.live) {
        Some(AccessibilityLive::Polite) => accesskit::Live::Polite,
        Some(AccessibilityLive::Assertive) => accesskit::Live::Assertive,
        None => accesskit::Live::Off,
    });
    let label = declaration.and_then(|declaration| declaration.label.as_ref());
    let named = if role == Role::Label {
        // Consumers name a Label, and ancestors named from descendants, by its value,
        // so a declared label replaces the visible text rather than prefixing it.
        let text = text.and_then(|text| match text {
            NodeText::Content(text) | NodeText::Value(text) => Some(text),
            NodeText::Descendants => None,
        });
        if let Some(value) = label.map(AccessibilityText::as_str).or(text) {
            node.set_value(value);
        }
        // A Label keeps its visible text, so a tooltip only ever describes it.
        true
    } else {
        if let Some(NodeText::Value(value)) = text {
            node.set_value(value);
        }
        // Only a Label carries content in its value; any other role carries it as
        // the name itself, as a paragraph or unrealized row publishes no children.
        let content = match text {
            Some(NodeText::Content(content)) if !content.is_empty() => Some(content),
            Some(NodeText::Content(_) | NodeText::Value(_) | NodeText::Descendants) | None => None,
        };
        let name = label.map(AccessibilityText::as_str).or(content);
        if let Some(name) = name {
            node.set_label(name);
        }
        name.is_some() || matches!(text, Some(NodeText::Descendants))
    };
    if role == Role::Heading {
        // The catalogue has one undifferentiated header role.
        node.set_level(1);
    }
    let Some(declaration) = declaration else {
        return node;
    };
    // Native controls own live values even when their declared role changes.
    if role != Role::Label
        && !matches!(shape, Shape::Input | Shape::Slider | Shape::Stepper { .. })
        && let Some(value) = &declaration.value
    {
        if let (Some(now), Some(min), Some(max)) = (value.now(), value.min(), value.max()) {
            node.set_numeric_value(now);
            node.set_min_numeric_value(min);
            node.set_max_numeric_value(max);
        }
        // macOS reads string values before numeric values, hiding native progress.
        if !(role == Role::ProgressIndicator && value.now().is_some())
            && let Some(text) = value.as_text()
        {
            node.set_value(text.as_str());
        }
    }
    let hint = declaration.hint.as_ref().map(AccessibilityText::as_str);
    let tooltip = declaration.tooltip.as_ref().map(AccessibilityText::as_str);
    let description = if named {
        hint.or(tooltip)
    } else {
        // Without it an icon-only button reads as just "button". The tooltip is not
        // repeated as the description. AccessKit's own `tooltip` property is left
        // unset: the macOS adapter never reads it.
        if let Some(tooltip) = tooltip {
            node.set_label(tooltip);
        }
        hint
    };
    if let Some(description) = description {
        node.set_description(description);
    }
    let state = declaration.state;
    if state.disabled {
        node.set_disabled();
    }
    if state.busy {
        node.set_busy();
    }
    // Tri-state fields: absent means not applicable, which differs from `false`.
    if let Some(selected) = state.selected {
        node.set_selected(selected);
    }
    if let Some(expanded) = state.expanded {
        node.set_expanded(expanded);
    }
    if let Some(checked) = state.checked {
        node.set_toggled(match checked {
            Checked::False => accesskit::Toggled::False,
            Checked::True => accesskit::Toggled::True,
            Checked::Mixed => accesskit::Toggled::Mixed,
        });
    }
    node
}

// GPUI synthetic nodes pass through unchanged. Bounds do not translate children;
// keep every node in physical window space and leave transforms unset.
fn physical_bounds(bounds: Bounds<Pixels>, scale: f32) -> accesskit::Rect {
    accesskit::Rect {
        x0: f64::from(f32::from(bounds.left()) * scale),
        y0: f64::from(f32::from(bounds.top()) * scale),
        x1: f64::from(f32::from(bounds.right()) * scale),
        y1: f64::from(f32::from(bounds.bottom()) * scale),
    }
}

/// A shown combobox popup's relation, resolved at publish time because only the host's
/// map knows the list's platform id: the input entry and the list's mapped id.
#[derive(Clone, Copy)]
struct Controls {
    input: Index,
    list: accesskit::NodeId,
}

impl Controls {
    /// Sets `controls` on the entry at `position` when it is the shown popup's input.
    fn apply(controls: Option<Self>, position: Index, node: &mut Node) {
        if let Some(controls) = controls
            && controls.input.0 == position.0
        {
            node.set_controls(vec![controls.list]);
        }
    }
}

struct Publication {
    #[cfg(any(test, feature = "test-support"))]
    node_clones: usize,
    nodes: Vec<(accesskit::NodeId, Node)>,
    roots: Vec<accesskit::NodeId>,
    focus: Option<accesskit::NodeId>,
    targets: Vec<actions::Target>,
}

impl Publication {
    /// Adds `node` after the tree's roots, as a child of the host.
    fn push_root(&mut self, id: accesskit::NodeId, node: Node) {
        self.nodes.push((id, node));
        self.roots.push(id);
    }

    /// Makes the roots, then `elements` (the nodes GPUI's own elements gave the host),
    /// the host's children, and points its active descendant at the focused node.
    fn attach(&self, host: &mut Node, elements: &[accesskit::NodeId]) {
        host.set_children([self.roots.as_slice(), elements].concat());
        if let Some(focus) = self.focus {
            host.set_active_descendant(focus);
        } else {
            host.clear_active_descendant();
        }
    }
}

mod actions;
pub(super) mod lists;
mod popovers;

#[cfg(test)]
#[path = "../tests/sticky_a11y.rs"]
mod sticky_a11y;

#[cfg(test)]
#[path = "../tests/list_selection_a11y.rs"]
mod list_selection_a11y;

#[cfg(test)]
#[path = "../tests/combobox_a11y.rs"]
mod combobox_a11y;

#[cfg(test)]
#[path = "../tests/split_a11y.rs"]
mod split_a11y;

#[cfg(test)]
#[path = "../tests/outline_a11y.rs"]
mod outline_a11y;

mod dividers;

pub(crate) use actions::{AccessibilityAction, ActionTarget, Target};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod frame_tests;

#[cfg(test)]
mod semantics_tests;

#[cfg(test)]
mod tooltips_tests;

#[cfg(test)]
mod values_tests;

#[cfg(test)]
mod debug_tests;

/// Headless measurement of the production snapshot and publication pipeline.
/// GPUI's test platform cannot activate its adapter, so this explicitly models the
/// publication sink; it does not measure GPUI repair, listener boxes or platform diff.
#[cfg(feature = "test-support")]
#[path = "../test_support/a11y_measurement.rs"]
pub mod measurement;

/// Reusable bounded summary traversal storage for one menu scan.
pub(super) use lists::PrefixSearch;

/// Menu search uses the same declared name or bounded subtree text as list rows.
pub(super) fn navigation_name_matches<'tree>(
    tree: &'tree Tree,
    node: dekto_core::NodeRef<'tree>,
    prefix: &str,
    search: &mut PrefixSearch<'tree>,
) -> bool {
    if let Some(label) = props(node)
        .and_then(|props| props.accessibility.as_deref())
        .and_then(|declaration| declaration.label.as_ref())
    {
        let mut folded = label.as_str().chars().flat_map(char::to_lowercase);
        return prefix
            .chars()
            .all(|character| folded.next() == Some(character));
    }
    search.matches(tree, node, prefix)
}
