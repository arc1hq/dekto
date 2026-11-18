//! Synthetic semantics and physical window geometry built only for an active
//! platform adapter. All input here is Rust-owned state.
use super::{
    Renderer,
    layout::Origin,
    nodes::{Content, Slot},
    props,
};
use gpui::{
    A11ySubtreeBuilder, Bounds, Pixels,
    accesskit::{self, Node, Role},
};
#[cfg(debug_assertions)]
use std::collections::HashSet;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use tansy_core::{
    Accessibility, AccessibilityLive, AccessibilityRole, AccessibilityText, Checked, NodeId, Props,
    Tree,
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
    names: HashMap<NodeId, Box<str>>,
}

impl Cache {
    /// The content-only summary of `node`, derived at most once per tree revision.
    fn content_name(&self, tree: &Tree, node: tansy_core::NodeRef<'_>) -> String {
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
#[allow(clippy::large_enum_variant)] // One per surface; boxing would allocate per rebuilt frame.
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
                    .map(tansy_core::editing::EditState::revision)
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

    pub(crate) fn emit(&self, builder: &mut A11ySubtreeBuilder<'_>) {
        let mut shared = self.0.borrow_mut();
        if let Some(snapshot) = shared.snapshot.take() {
            let mut publication = snapshot.publish(|id| builder.synthetic_node_id(id));
            for (id, node) in publication.nodes.drain(..) {
                let pushed = builder.push_child(id, node);
                debug_assert!(pushed, "synthetic identities are unique within the host");
            }
            // push_child appends every node to the host. Overwrite that flat list
            // after all pushes, or descendants would have two parents.
            publication.attach(builder.parent_node());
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
}

#[cfg(test)]
impl Renderer {
    /// Physical snapshot bounds for checking the shared paint geometry in native tests.
    pub(crate) fn accessibility_bounds(
        &self,
        tree: &Tree,
        node: NodeId,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> Option<accesskit::Rect> {
        self.accessibility_node(tree, node, viewport, scale)
            .and_then(|node| node.bounds())
    }

    /// A fresh snapshot as the host emits it: a Window root (`AccessKit` id 0) over the
    /// host Group (id 1) that holds the published roots; Tansy ids map unchanged.
    pub(crate) fn accessibility_update(
        &self,
        tree: &Tree,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> accesskit::TreeUpdate {
        tests::update(Snapshot::build(tree, self, viewport, scale))
    }

    /// The node the cached snapshot holds for `target`, as quiet frames publish it.
    pub(crate) fn cached_accessibility_node(&self, target: ActionTarget) -> Option<Node> {
        self.a11y_cache
            .snapshot
            .as_ref()?
            .entries
            .iter()
            .find(|entry| entry.target == target)
            .map(|entry| entry.node.clone())
    }

    /// The node a fresh snapshot publishes for `node`, if it publishes one.
    pub(crate) fn accessibility_node(
        &self,
        tree: &Tree,
        node: NodeId,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> Option<Node> {
        Snapshot::build(tree, self, viewport, scale)
            .entries
            .into_iter()
            .find(|entry| entry.id == node)
            .map(|entry| entry.node)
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
        tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(stepper))
            if stepper.date.is_some() =>
        {
            let value = stepper.state.value();
            debug_assert!(
                value.fract() == 0.0
                    && (f64::from(tansy_core::MIN_DAY)..=f64::from(tansy_core::MAX_DAY))
                        .contains(&value)
            );
            // Integral and within the civil range, so the cast is exact.
            #[allow(clippy::cast_possible_truncation)]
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

    // Index is issued by append and only references an already inserted entry.
    #[allow(clippy::indexing_slicing)]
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
                .map(tansy_core::SliderState::value)
                .or_else(|| {
                    tree.stepper_state(entry.id)
                        .map(tansy_core::StepperState::value)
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
                props.scroll != tansy_core::Scroll::None && props.list.is_none()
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
                    Some(tansy_core::Layer::Modal(_) | tansy_core::Layer::Sheet(_))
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
        // The index space is created exclusively by append, in lockstep with ids.
        #[allow(clippy::indexing_slicing)]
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
        // append creates both index spaces in lockstep; no external indices enter.
        #[allow(clippy::indexing_slicing)]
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
        // append creates both index spaces in lockstep; no external indices enter.
        #[allow(clippy::indexing_slicing)]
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
/// they follow the link, not the published role, so a declared role keeps them.
/// Inputs without the link pay one `Option` check.
fn input_semantics(node: &mut Node, core: tansy_core::NodeRef<'_>, renderer: &Renderer) {
    if let tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input)) = core.kind() {
        if !input.editable {
            node.set_read_only();
        }
        if !input.placeholder.is_empty() {
            node.set_placeholder(input.placeholder.clone());
        }
        if input.combobox.is_some() {
            #[cfg(test)]
            COMBOBOX_INPUTS.with(|count| count.set(count.get() + 1));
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
    core: tansy_core::NodeRef<'_>,
    list: bool,
    row: Option<lists::RowSemantics>,
) -> Option<Node> {
    let properties = props(core);
    let declaration = properties.and_then(|props| props.accessibility.as_deref());
    semantic_role(core, properties, list, row.is_some(), state.clips)
        .map(|role| {
            if declaration
                .and_then(|declaration| declaration.role)
                .is_none()
            {
                row.map_or(role, |row| row.role)
            } else {
                role
            }
        })
        .map_or_else(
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
        if !root || (renderer.topmost_blocking.is_none() && renderer.popovers.is_empty()) {
            // These links contain only realized nodes, including when there are no layers.
            pending.extend(
                children
                    .iter()
                    .rev()
                    .map(|&slot| Work::Realized(Realized { slot, ..work })),
            );
            return;
        }
        let start = renderer.topmost_blocking.map_or(0, |topmost| {
            children
                .iter()
                .position(|&child| renderer.nodes.get(child).id == topmost)
                .unwrap_or_else(|| {
                    unreachable!("the topmost blocking layer is a realized root child")
                })
        });
        for &child in children.iter().skip(start).rev() {
            let layer = renderer.layers.contains_key(&renderer.nodes.get(child).id);
            if layer {
                self.queue_layer(renderer, child, work, scale, pending);
            } else if renderer.topmost_blocking.is_none() {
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
    core: tansy_core::NodeRef<'_>,
    bounds: Bounds<Pixels>,
    work: Realized,
    scale: f32,
) -> accesskit::Rect {
    // A numeric Stepper is all arrows and publishes their clipped box; a date field's
    // `stepper_geometry` is only its arrow face, so it publishes its whole box.
    let bounds = if matches!(
        core.kind(),
        tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(stepper)) if stepper.date.is_none()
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
    core: tansy_core::NodeRef<'_>,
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
    core: tansy_core::NodeRef<'_>,
    mut actions: actions::Actions,
) -> (actions::Actions, bool) {
    group_orientation(node, core);
    let slider = match core.kind() {
        tansy_core::NodeKind::Element(tansy_core::Kind::Slider(slider)) => Some(slider),
        _ => None,
    };
    if let Some(slider) = slider {
        slider_semantics(node, slider);
        actions = actions.on_slider(slider);
    }
    let stepper = match core.kind() {
        tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(stepper)) => Some(stepper),
        _ => None,
    };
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
fn group_orientation(node: &mut Node, core: tansy_core::NodeRef<'_>) {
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
            tansy_core::FocusGroupOrientation::Horizontal => {
                node.set_orientation(accesskit::Orientation::Horizontal);
            }
            tansy_core::FocusGroupOrientation::Vertical => {
                node.set_orientation(accesskit::Orientation::Vertical);
            }
            tansy_core::FocusGroupOrientation::Both => {}
        }
    }
}

/// A Slider's range, step, page jump, orientation and live value, and `disabled` from
/// its native prop. The step is published only for a stepped slider: a continuous one
/// moves by 1% of its range, which is not a value grid.
fn slider_semantics(node: &mut Node, slider: &tansy_core::SliderProps) {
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

/// The role a realized node publishes, before a declared `none` drops it: a declared
/// role wins (a declared `textbox` on a multiline input publishes as one); otherwise a
/// modal layer is a `Dialog`, a `"menu"` popover a `Menu`, a `"tab"` popover a
/// `Dialog` (published without the modal flag), a passive (`"none"`) popover the
/// role of the View it is, an outline list a `Tree` (macOS
/// `AXOutline`), any other list that declares `selection` a `ListBox` (macOS
/// `AXList`, whose rows and selected rows the adapter answers) and any other list a
/// `List`, a list row a `ListItem` (an outline row's semantics make it a `TreeItem`),
/// a multiline input its own role, a single-line input with a `combobox` link an
/// `EditableComboBox` (macOS `AXComboBox`, still a text input),
/// and anything else takes its implicit role.
fn semantic_role(
    core: tansy_core::NodeRef<'_>,
    properties: Option<&Props>,
    list: bool,
    row: bool,
    clips: bool,
) -> Option<Role> {
    let declaration = properties.and_then(|props| props.accessibility.as_deref());
    let layer = properties
        .and_then(|props| props.layer.as_deref())
        .and_then(|layer| match layer {
            tansy_core::Layer::Popover(popover) => match popover.navigation {
                tansy_core::PopoverNavigation::Menu => Some(Role::Menu),
                tansy_core::PopoverNavigation::Tab => Some(Role::Dialog),
                // A passive popup leaves the page in charge, as AppKit's combobox list
                // is no dialog; it is an ordinary View.
                tansy_core::PopoverNavigation::None => None,
            },
            tansy_core::Layer::Modal(_) | tansy_core::Layer::Sheet(_) => Some(Role::Dialog),
        });
    match declaration.and_then(|declaration| declaration.role) {
        Some(AccessibilityRole::TextBox) if is_multiline_input(core) => {
            Some(Role::MultilineTextInput)
        }
        Some(declared) => declared_role(declared),
        None if layer.is_some() => layer,
        None if list => Some(lists::list_role(properties)),
        None if row => Some(Role::ListItem),
        None if is_multiline_input(core) => Some(Role::MultilineTextInput),
        None if is_combobox_input(core) => Some(Role::EditableComboBox),
        None => implicit_role(Shape::of_node(core), properties, declaration, clips),
    }
}

fn is_multiline_input(node: tansy_core::NodeRef<'_>) -> bool {
    matches!(node.kind(), tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input)) if input.multiline.is_some())
}

fn is_combobox_input(node: tansy_core::NodeRef<'_>) -> bool {
    matches!(node.kind(), tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input)) if input.combobox.is_some())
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
    fn of_node(node: tansy_core::NodeRef<'_>) -> Self {
        match node.kind() {
            tansy_core::NodeKind::Root => Self::Root,
            tansy_core::NodeKind::Element(tansy_core::Kind::View(_)) => Self::View,
            tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(stepper)) => Self::Stepper {
                date: stepper.date.is_some(),
            },
            tansy_core::NodeKind::Element(tansy_core::Kind::Slider(_)) => Self::Slider,
            tansy_core::NodeKind::Element(tansy_core::Kind::ActivityIndicator(indicator)) => {
                Self::Indicator {
                    animating: indicator.animating,
                }
            }
            tansy_core::NodeKind::Element(tansy_core::Kind::Text(_)) => Self::Paragraph,
            tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(_)) => Self::Input,
            tansy_core::NodeKind::Element(tansy_core::Kind::Image(_)) => Self::Image,
            tansy_core::NodeKind::Element(tansy_core::Kind::Raw(_)) => {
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
    let focusable = properties.is_some_and(|props| props.focusable);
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

/// The text of a realized node.
fn realized_text<'a>(tree: &'a Tree, state: &'a super::NodeState) -> Option<NodeText<'a>> {
    // The paragraph's text is cached by its derived state and re-read only when
    // its inline content changes, so publishing it costs one copy and no walk.
    match &state.content {
        Content::Paragraph(paragraph) => Some(NodeText::Content(paragraph.content())),
        Content::Input(_) => Some(NodeText::Value(
            tree.edit_state(state.id)
                .unwrap_or_else(|| unreachable!("a TextInput owns edit state"))
                .text(),
        )),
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
    node: tansy_core::NodeRef<'_>,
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
    node: tansy_core::NodeRef<'_>,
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
    fn attach(&self, host: &mut Node) {
        host.set_children(self.roots.clone());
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
mod tests {
    use super::*;
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, Props};

    pub(super) fn id(value: u64) -> NodeId {
        NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
    }

    pub(super) fn tree(ops: Vec<Op>) -> Tree {
        let mut tree = Tree::default();
        tree.add_root(id(0))
            .unwrap_or_else(|error| unreachable!("test root: {error}"));
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
        .unwrap_or_else(|error| unreachable!("test batch: {error}"));
        tree
    }

    pub(super) fn create(value: u64, kind: Kind, parent: u64) -> Vec<Op> {
        vec![
            Op::Create {
                id: id(value),
                kind,
            },
            Op::Append {
                parent: id(parent),
                child: id(value),
            },
        ]
    }

    pub(super) fn update(snapshot: Snapshot) -> accesskit::TreeUpdate {
        let publication = snapshot.publish(|id| accesskit::NodeId(id.get()));
        let mut host = Node::new(Role::Group);
        host.set_active_descendant(accesskit::NodeId(u64::MAX));
        // Model GPUI's intermediate flat parent list before the final overwrite.
        host.set_children(
            publication
                .nodes
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
        );
        publication.attach(&mut host);
        let mut root = Node::new(Role::Window);
        root.set_children(vec![accesskit::NodeId(1)]);
        let mut nodes = publication.nodes;
        nodes.extend([(accesskit::NodeId(0), root), (accesskit::NodeId(1), host)]);
        accesskit::TreeUpdate {
            tree_id: accesskit::TreeId::ROOT,
            nodes,
            tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
            focus: accesskit::NodeId(1),
        }
    }

    // Bounds come from the shared paint geometry like every other node (see the
    // geometry tests below); this checks only what is specific to inputs.
    #[test]
    fn multiline_inputs_publish_textarea_for_implicit_and_declared_textbox_roles()
    -> Result<(), Box<dyn std::error::Error>> {
        for declared in [None, Some(AccessibilityRole::TextBox)] {
            let mut props = tansy_core::TextInputProps {
                multiline: Some(tansy_core::Multiline::new(
                    tansy_core::InputEnter::Newline,
                    1,
                    None,
                )?),
                ..tansy_core::TextInputProps::default()
            };
            props.props.accessibility = Some(Box::new(Accessibility {
                role: declared,
                ..Accessibility::default()
            }));
            let tree = tree(create(65_536, Kind::TextInput(Box::new(props)), 0));
            let renderer = Renderer::new(&tree, id(0));
            let published = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
            let node = published
                .nodes
                .iter()
                .find(|(node, _)| *node == accesskit::NodeId(65_536))
                .ok_or("input")?;
            assert_eq!(node.1.role(), Role::MultilineTextInput);
        }
        Ok(())
    }

    #[test]
    fn text_input_publishes_its_live_value_not_its_placeholder() {
        let props = tansy_core::TextInputProps {
            default_value: "draft".into(),
            placeholder: "never the value".into(),
            ..tansy_core::TextInputProps::default()
        };
        let tree = tree(create(65_536, Kind::TextInput(Box::new(props)), 0));
        let renderer = Renderer::new(&tree, id(0));
        let published = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
        let node = published
            .nodes
            .iter()
            .find(|(node, _)| *node == accesskit::NodeId(65_536))
            .map_or_else(
                || unreachable!("published test input"),
                |(_, node)| node.clone(),
            );
        assert_eq!(node.role(), Role::TextInput);
        assert_eq!(node.value(), Some("draft"));
        assert_eq!(node.placeholder(), Some("never the value"));
    }

    #[test]
    fn builder_flattens_containers_omits_hidden_and_uses_cached_paragraph_text() {
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        ops.extend(create(
            65_537,
            Kind::View(Props {
                press: true,
                focusable: true,
                ..Props::default()
            }),
            65_536,
        ));
        ops.extend(create(65_538, Kind::Text(Props::default()), 65_537));
        ops.extend(create(65_539, Kind::Raw("Save ".into()), 65_538));
        ops.extend(create(
            65_540,
            Kind::Text(Props {
                focusable: true,
                ..Props::default()
            }),
            65_538,
        ));
        ops.extend(create(65_541, Kind::Raw("file".into()), 65_540));
        ops.extend(create(
            65_542,
            Kind::View(Props {
                hidden: true,
                ..Props::default()
            }),
            0,
        ));
        ops.extend(create(
            65_543,
            Kind::View(Props {
                focusable: true,
                ..Props::default()
            }),
            65_542,
        ));
        ops.extend(create(
            65_544,
            Kind::View(Props {
                focusable: true,
                ..Props::default()
            }),
            0,
        ));
        let tree = tree(ops);
        let mut renderer = Renderer::new(&tree, id(0));
        renderer.focus.target = Some(id(65_537));
        let first = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
        let second = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
        assert_eq!(
            first.nodes, second.nodes,
            "stable identities and semantic data"
        );
        let consumer = accesskit_consumer::Tree::new(first, true);
        let state = consumer.state();
        assert_eq!(
            state.focus().and_then(|node| state.locate_node(node.id())),
            Some((accesskit::NodeId(65_537), accesskit::TreeId::ROOT))
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_538), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .value()
                .as_deref(),
            Some("Save file")
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_537), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .role(),
            Role::Button
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_544), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .role(),
            Role::Group
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_538), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .role(),
            Role::Label
        );
        for omitted in [65_536, 65_539, 65_540, 65_541, 65_542, 65_543] {
            assert!(
                state
                    .node_by_tree_local_id(accesskit::NodeId(omitted), accesskit::TreeId::ROOT)
                    .is_none()
            );
        }
    }

    #[derive(Default)]
    pub(super) struct Changes {
        updated: usize,
        removed: usize,
    }

    impl accesskit_consumer::TreeChangeHandler for Changes {
        fn node_added(&mut self, _: &accesskit_consumer::Node<'_>) {}

        fn node_updated(
            &mut self,
            _: &accesskit_consumer::Node<'_>,
            _: &accesskit_consumer::Node<'_>,
        ) {
            self.updated += 1;
        }

        fn focus_moved(
            &mut self,
            _: Option<&accesskit_consumer::Node<'_>>,
            _: Option<&accesskit_consumer::Node<'_>>,
        ) {
        }

        fn node_removed(&mut self, _: &accesskit_consumer::Node<'_>) {
            self.removed += 1;
        }
    }

    #[test]
    fn successive_frames_replace_the_host_children_and_focus_without_orphans() {
        let mut snapshot = Snapshot::default();
        let parent = snapshot.append(
            id(65_536),
            Node::new(Role::Button),
            actions::Actions::default(),
            None,
        );
        let child = snapshot.append(
            id(65_537),
            Node::new(Role::Label),
            actions::Actions::default(),
            Some(parent),
        );
        snapshot.focus = Some(child);
        let mut consumer = accesskit_consumer::Tree::new(update(snapshot), true);
        let mut changes = Changes::default();
        consumer.update_and_process_changes(update(Snapshot::default()), &mut changes);
        assert_eq!(changes.removed, 2);
        assert_eq!(
            consumer
                .state()
                .focus()
                .and_then(|node| consumer.state().locate_node(node.id())),
            Some((accesskit::NodeId(1), accesskit::TreeId::ROOT))
        );
        let mut unchanged = Changes::default();
        consumer.update_and_process_changes(update(Snapshot::default()), &mut unchanged);
        assert_eq!(unchanged.updated, 0);
        assert_eq!(unchanged.removed, 0);
    }

    #[test]
    fn wide_and_deep_snapshots_load_in_consumer_with_one_parent_per_node() {
        let mut snapshot = Snapshot::default();
        let parent = snapshot.append(
            id(65_536),
            Node::new(Role::Group),
            actions::Actions::default(),
            None,
        );
        for offset in 1..=20_000 {
            snapshot.append(
                id(65_536 + offset),
                Node::new(Role::Button),
                actions::Actions::default(),
                Some(parent),
            );
        }
        let mut cursor = parent;
        for offset in 20_001..=25_000 {
            cursor = snapshot.append(
                id(65_536 + offset),
                Node::new(Role::Group),
                actions::Actions::default(),
                Some(cursor),
            );
        }
        snapshot.focus = Some(cursor);
        let consumer = accesskit_consumer::Tree::new(update(snapshot), true);
        assert_eq!(
            consumer
                .state()
                .focus()
                .and_then(|node| consumer.state().locate_node(node.id())),
            Some((accesskit::NodeId(90_536), accesskit::TreeId::ROOT))
        );
    }

    #[test]
    fn unpublished_focus_falls_back_to_host_and_empty_snapshot_clears_children() {
        let tree = tree(Vec::new());
        let mut renderer = Renderer::new(&tree, id(0));
        renderer.focus.target = Some(id(65_536));
        let consumer = accesskit_consumer::Tree::new(
            update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0)),
            true,
        );
        assert_eq!(
            consumer
                .state()
                .focus()
                .and_then(|node| consumer.state().locate_node(node.id())),
            Some((accesskit::NodeId(1), accesskit::TreeId::ROOT))
        );
        assert_eq!(
            consumer
                .state()
                .node_by_tree_local_id(accesskit::NodeId(1), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .children()
                .count(),
            0
        );
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;
    use crate::tests::OpenActive;
    use crate::{Options, application::Surface};
    use gpui::TestAppContext;
    use tansy_core::{
        Batch, ItemExtent, Kind, Length, ListAxis, ListConfig, NonNegative, Op, Overscan,
        PROTOCOL_VERSION, Props, Style,
    };

    fn frame_list_config() -> Result<Box<ListConfig>, tansy_core::ValueError> {
        Ok(Box::new(ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: ListAxis::Vertical,
            extent: tansy_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
            overscan: Some(Overscan::new(0.0)?),
        }))
    }

    #[test]
    fn inactive_frames_build_nothing_and_active_builder_visits_only_rows_in_view()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = NodeId::new(0)?;
        let list = NodeId::new(65_536)?;
        let mut tree = Tree::default();
        tree.add_root(root)?;
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            Surface::new(
                tree,
                root,
                Options::default().background,
                Rc::new(|_| {}),
                window,
                cx,
            )
        });
        let mut ops = vec![
            Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(frame_list_config()?),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(200.0)?)),
                        height: Some(Length::Points(NonNegative::new(100.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: list,
            },
        ];
        for offset in 0..20_000 {
            let row = NodeId::new(65_537 + offset)?;
            ops.extend([
                Op::Create {
                    id: row,
                    kind: Kind::View(Props {
                        press: true,
                        accessibility: Some(Box::new(row_declaration(offset)?)),
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: list,
                    child: row,
                },
            ]);
        }
        cx.update(|window, cx| {
            assert!(!window.is_a11y_active());
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        for _ in 0..3 {
            cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
        }
        // An accessibility-only commit is no reason to build either.
        relabel_first_row(cx, &entity)?;
        cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
        let neighbour = NodeId::new(65_542)?; // Estimated, after the five rows in view.
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            assert!(surface.renderer.frames() > 0);
            assert_eq!(surface.renderer.counters().a11y_builds, 0);
            assert_eq!(surface.renderer.counters().a11y_listeners, 0);
            let realised = surface.renderer.list_window(list);
            assert_eq!(realised.len(), 5);
            let snapshot =
                Snapshot::build(&surface.tree, &surface.renderer, Bounds::default(), 2.0);
            let first = snapshot
                .entries
                .iter()
                .find(|entry| entry.id.get() == 65_537)
                .unwrap_or_else(|| unreachable!("first row is realised"));
            assert_eq!(first.node.label(), Some("Row 1"));
            assert_eq!(first.node.description(), Some("Opens it"));
            assert_eq!(
                snapshot
                    .entries
                    .iter()
                    .filter(|entry| entry.id != list)
                    .map(|entry| entry.id)
                    .collect::<Vec<_>>(),
                realised.into_iter().chain([neighbour]).collect::<Vec<_>>()
            );
            let _consumer = accesskit_consumer::Tree::new(tests_update(snapshot), true);
        });
        Ok(())
    }

    fn relabel_first_row(
        cx: &mut gpui::VisualTestContext,
        entity: &gpui::Entity<Surface>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let patch = Op::Patch {
            id: NodeId::new(65_537)?,
            props: tansy_core::PropsPatch {
                accessibility: Some(Box::new(tansy_core::Patch::Set(row_declaration(1)?))),
                ..tansy_core::PropsPatch::default()
            },
        };
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: PROTOCOL_VERSION,
                        ops: vec![patch],
                    },
                    cx,
                )
            })
        })?;
        Ok(())
    }

    fn row_declaration(
        offset: u64,
    ) -> Result<tansy_core::Accessibility, Box<dyn std::error::Error>> {
        Ok(tansy_core::Accessibility {
            label: tansy_core::AccessibilityText::new(format!("Row {offset}"))?,
            hint: tansy_core::AccessibilityText::new("Opens it".into())?,
            ..tansy_core::Accessibility::default()
        })
    }

    fn geometry_tree() -> Result<Tree, Box<dyn std::error::Error>> {
        use tansy_core::Scroll;
        let points = |value| NonNegative::new(value).map(Length::Points);
        let view = |height, scroll, press| -> Result<Kind, Box<dyn std::error::Error>> {
            Ok(Kind::View(Props {
                scroll,
                press,
                style: Style {
                    width: Some(points(180.0)?),
                    height: Some(points(height)?),
                    shrink: Some(NonNegative::new(0.0)?),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }))
        };
        let Kind::View(mut outer_props) = view(100.0, Scroll::Vertical, false)? else {
            unreachable!("view fixture")
        };
        outer_props.style.width = Some(points(200.0)?);
        let mut ops = tests::create(65_536, Kind::View(outer_props), 0);
        // An unlabelled nested scroller must still be published as a clipping parent.
        ops.extend(tests::create(
            65_537,
            view(60.0, Scroll::Vertical, false)?,
            65_536,
        ));
        for index in 0..12 {
            ops.extend(tests::create(
                65_540 + index,
                view(20.0, Scroll::None, true)?,
                65_537,
            ));
        }
        let Kind::View(mut list_props) = view(60.0, Scroll::None, false)? else {
            unreachable!("view fixture")
        };
        list_props.list = Some(Box::new(ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: ListAxis::Vertical,
            extent: tansy_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
            overscan: Some(Overscan::new(80.0)?),
        }));
        ops.extend(tests::create(65_552, Kind::View(list_props), 65_536));
        for index in 0..20 {
            ops.extend(tests::create(
                65_560 + index,
                view(20.0, Scroll::None, true)?,
                65_552,
            ));
        }
        ops.extend(tests::create(
            65_580,
            view(200.0, Scroll::None, false)?,
            65_536,
        ));
        Ok(tests::tree(ops))
    }

    struct GeometryState {
        tree: Tree,
        renderer: Renderer,
        snapshot: Option<Snapshot>,
    }

    struct GeometryView(Rc<RefCell<GeometryState>>);

    impl gpui::Render for GeometryView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled;
            let prepaint = self.0.clone();
            let paint = self.0.clone();
            gpui::canvas(
                move |bounds, window, _| {
                    // Nonzero fractional origin catches host-relative coordinates
                    // and verifies that absolute edges use the paint snapping rule.
                    let bounds = Bounds {
                        origin: bounds.origin + gpui::point(gpui::px(13.25), gpui::px(9.75)),
                        size: bounds.size,
                    };
                    let mut state = prepaint.borrow_mut();
                    let GeometryState {
                        tree,
                        renderer,
                        snapshot,
                    } = &mut *state;
                    renderer.layout(tree, bounds, window);
                    *snapshot = Some(Snapshot::build(
                        tree,
                        renderer,
                        bounds,
                        window.scale_factor(),
                    ));
                    bounds
                },
                move |_, bounds, window, cx| {
                    let mut state = paint.borrow_mut();
                    let GeometryState {
                        tree,
                        renderer,
                        snapshot,
                    } = &mut *state;
                    renderer.paint(
                        tree,
                        renderer.window_fill(Options::default().background),
                        bounds,
                        window,
                        cx,
                    );
                    assert_painted_geometry(
                        snapshot
                            .as_ref()
                            .unwrap_or_else(|| unreachable!("prepaint snapshot")),
                        renderer,
                        window.scale_factor(),
                    );
                },
            )
            .size_full()
        }
    }

    fn assert_painted_geometry(snapshot: &Snapshot, renderer: &Renderer, scale: f32) {
        let mut compared = 0;
        for entry in &snapshot.entries {
            assert!(entry.node.transform().is_none());
            if let Some(painted) = renderer.painted_bounds(entry.id) {
                let expected = accesskit::Rect {
                    x0: f64::from(f32::from(painted.left()) * scale),
                    y0: f64::from(f32::from(painted.top()) * scale),
                    x1: f64::from(f32::from(painted.right()) * scale),
                    y1: f64::from(f32::from(painted.bottom()) * scale),
                };
                assert_eq!(entry.node.bounds(), Some(expected), "node {:?}", entry.id);
                compared += 1;
            }
        }
        assert!(compared >= 5);
    }

    fn geometry_scroll(
        state: &Rc<RefCell<GeometryState>>,
        cx: &mut gpui::VisualTestContext,
        entity: &gpui::Entity<GeometryView>,
        target: u64,
        amount: f32,
        outer: bool,
    ) {
        let mut state = state.borrow_mut();
        let bounds = state
            .renderer
            .painted_bounds(tests::id(target))
            .unwrap_or_else(|| unreachable!("painted target"));
        let position = if outer {
            bounds.origin + gpui::point(gpui::px(190.0), gpui::px(95.0))
        } else {
            bounds.center()
        };
        assert!(
            state
                .renderer
                .scroll(position, gpui::point(gpui::px(0.0), gpui::px(-amount)))
        );
        drop(state);
        cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
    }

    fn geometry_at_scale(scale: f32) -> Result<(), Box<dyn std::error::Error>> {
        use accesskit_consumer::{FilterResult, common_filter};
        let tree = geometry_tree()?;
        let root = NodeId::new(0)?;
        let state = Rc::new(RefCell::new(GeometryState {
            renderer: Renderer::new(&tree, root),
            tree,
            snapshot: None,
        }));
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(|_, _| GeometryView(state.clone()));
        cx.simulate_scale_factor_change(scale);
        let initial = state
            .borrow()
            .snapshot
            .as_ref()
            .unwrap_or_else(|| unreachable!("frame snapshot"))
            .entries
            .iter()
            .find(|entry| entry.id.get() == 65_540)
            .unwrap_or_else(|| unreachable!("first row"))
            .node
            .bounds();
        geometry_scroll(&state, cx, &entity, 65_540, 80.0, false);
        geometry_scroll(&state, cx, &entity, 65_552, 40.0, false);
        geometry_scroll(&state, cx, &entity, 65_536, 20.0, true);
        cx.update(|window, _| {
            assert_eq!(window.scale_factor().to_bits(), scale.to_bits());
            let second = state
                .borrow_mut()
                .snapshot
                .take()
                .unwrap_or_else(|| unreachable!("frame snapshot"));
            let moved = second
                .entries
                .iter()
                .find(|entry| entry.id.get() == 65_540)
                .unwrap_or_else(|| unreachable!("first row"));
            assert_ne!(moved.node.bounds(), initial);
            // At scale 2, the half-pixel tie crosses zero; snap the final
            // absolute edge, rather than translating an already snapped edge.
            assert_eq!(
                moved.node.bounds().map(|bounds| bounds.y0.to_bits()),
                Some((-90.0 * f64::from(scale)).to_bits())
            );
            let consumer = accesskit_consumer::Tree::new(tests_update(second), true);
            let lookup = |id| {
                consumer
                    .state()
                    .node_by_tree_local_id(accesskit::NodeId(id), accesskit::TreeId::ROOT)
                    .unwrap_or_else(|| unreachable!("published geometry node"))
            };
            for id in [65_536, 65_537, 65_552] {
                assert!(lookup(id).clips_children());
            }
            assert_eq!(common_filter(&lookup(65_540)), FilterResult::ExcludeSubtree);
            assert_eq!(common_filter(&lookup(65_544)), FilterResult::Include);
            // Row 2 was placed by the List override at y=40, then scrolled by
            // 40 inside a List at y=60, itself moved by the outer scroll of 20.
            assert_eq!(
                lookup(65_562)
                    .bounding_box()
                    .unwrap_or_else(|| unreachable!("published geometry node"))
                    .y0
                    .to_bits(),
                ((if scale.to_bits() == 1.0_f32.to_bits() {
                    10.0
                } else {
                    19.0
                }) + 40.0 * f64::from(scale))
                .to_bits()
            );
        });
        Ok(())
    }

    #[test]
    fn prepaint_bounds_match_paint_and_clipping_after_nested_scroll_at_scale_one()
    -> Result<(), Box<dyn std::error::Error>> {
        geometry_at_scale(1.0)
    }

    #[test]
    fn prepaint_bounds_match_paint_and_clipping_after_nested_scroll_at_scale_two()
    -> Result<(), Box<dyn std::error::Error>> {
        geometry_at_scale(2.0)
    }

    fn tests_update(snapshot: Snapshot) -> accesskit::TreeUpdate {
        let publication = snapshot.publish(|id| accesskit::NodeId(id.get()));
        let mut root = Node::new(Role::Window);
        publication.attach(&mut root);
        let mut nodes = publication.nodes;
        nodes.push((accesskit::NodeId(0), root));
        accesskit::TreeUpdate {
            tree_id: accesskit::TreeId::ROOT,
            nodes,
            tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
            focus: accesskit::NodeId(0),
        }
    }
}

#[cfg(test)]
mod semantics;

#[cfg(test)]
mod tooltips;

#[cfg(test)]
mod values;

/// Headless measurement of the production snapshot and publication pipeline.
/// GPUI's test platform cannot activate its adapter, so this explicitly models the
/// publication sink; it does not measure GPUI repair, listener boxes or platform diff.
#[cfg(feature = "test-support")]
pub mod measurement {
    use super::{
        Bounds, Node, NodeId, Publication, Rc, Role, SharedSnapshot, Tree, accesskit, actions,
    };
    use crate::application::Surface;
    use gpui::{TestAppContext, VisualTestContext};
    use std::{
        hash::{Hash, Hasher},
        time::{Duration, Instant},
    };

    /// Work performed for one explicit publication after a drawn headless frame.
    #[derive(Debug, Default)]
    pub struct Sample {
        /// Time constructing semantic nodes from the retained tree and geometry.
        pub build: Duration,
        /// Time hashing identities, resolving edges, attaching the host and handing
        /// targets to the modeled paint sink, including retiring the previous frame.
        pub emit: Duration,
        /// Semantic nodes published, excluding the synthetic host.
        pub nodes: usize,
        /// Action registrations implied by the published targets (including Blur).
        pub listeners: usize,
        /// Snapshot builds; exactly zero when inactive.
        pub builds: usize,
        /// AccessKit node clones performed by publication; zero on changed frames.
        pub node_clones: usize,
    }

    /// Owns a production surface and a one-frame publication sink. Available only
    /// with test-support; never overrides the real platform's activation state.
    pub struct Harness {
        context: VisualTestContext,
        view: gpui::Entity<Surface>,
        shared: SharedSnapshot,
        publication: Option<Publication>,
        targets: Vec<actions::Target>,
    }

    impl Harness {
        /// Opens a 640×480 test window with a registered root at identity zero, active
        /// as a frontmost app's window is.
        ///
        /// # Errors
        /// Returns invalid-root or tree registration errors.
        pub fn new() -> Result<Self, crate::RunError> {
            let root = NodeId::new(0)?;
            let mut tree = Tree::default();
            tree.add_root(root)?;
            let mut context = TestAppContext::single();
            let window = context.open_window(
                gpui::size(gpui::px(640.0), gpui::px(480.0)),
                |window, cx| {
                    Surface::new(
                        tree,
                        root,
                        crate::Options::default().background,
                        Rc::new(|_| {}),
                        window,
                        cx,
                    )
                },
            );
            let view = window
                .root(&mut context)
                .unwrap_or_else(|_| unreachable!("new measurement window has a root"));
            let mut context = VisualTestContext::from_window(window.into(), &context);
            crate::headless::activate(&mut context);
            Ok(Self {
                context,
                view,
                shared: SharedSnapshot::default(),
                publication: None,
                targets: Vec::new(),
            })
        }

        /// Applies one batch and draws through the production surface.
        ///
        /// # Errors
        /// Returns atomic protocol validation failures.
        pub fn apply(&mut self, batch: tansy_core::Batch) -> Result<(), tansy_core::ApplyError> {
            self.context
                .update(|_, cx| self.view.update(cx, |surface, cx| surface.apply(batch, cx)))
        }

        /// Draws an unchanged frame through GPUI's test harness.
        pub fn redraw(&mut self) {
            self.context.update(|window, _| window.refresh());
            self.context.update(|window, cx| window.draw(cx).clear(cx));
        }

        /// Scrolls at the window center and draws the resulting frame. Returns
        /// whether the retained offset changed, so a benchmark cannot time a no-op.
        pub fn scroll(&mut self, delta: f32) -> bool {
            self.context.update(|_, cx| {
                self.view.update(cx, |surface, cx| {
                    let moved = surface.renderer.scroll(
                        gpui::point(gpui::px(100.0), gpui::px(100.0)),
                        gpui::point(gpui::px(0.0), gpui::px(delta)),
                    );
                    if moved {
                        cx.notify();
                    }
                    moved
                })
            })
        }

        /// Builds and consumes a snapshot as an active frame would, or performs no
        /// snapshot work when inactive. Timing excludes the preceding drawn frame.
        /// The sink retains at most one frame's nodes and targets.
        pub fn publish(&mut self, active: bool) -> Sample {
            if !active {
                self.publication = None;
                self.targets.clear();
                return Sample::default();
            }
            let mut builds = 0;
            let start = Instant::now();
            self.context.update(|window, cx| {
                self.view.update(cx, |surface, _| {
                    let before = surface.renderer.counters.a11y_builds;
                    self.shared.build(
                        &surface.tree,
                        &mut surface.renderer,
                        Bounds::new(
                            gpui::point(gpui::px(0.0), gpui::px(0.0)),
                            window.viewport_size(),
                        ),
                        window.scale_factor(),
                    );
                    builds = usize::from(surface.renderer.counters.a11y_builds != before);
                });
            });
            let build = start.elapsed();
            let start = Instant::now();
            let snapshot = self
                .shared
                .0
                .borrow_mut()
                .snapshot
                .take()
                .unwrap_or_else(|| unreachable!("build installs a snapshot"));
            // Match the pinned builder's hash of host identity followed by key.
            let mut publication = snapshot.publish(|id| {
                let mut hasher = std::hash::DefaultHasher::default();
                1_u64.hash(&mut hasher);
                id.hash(&mut hasher);
                accesskit::NodeId(hasher.finish())
            });
            let mut host = Node::new(Role::Group);
            publication.attach(&mut host);
            let nodes = publication.nodes.len();
            self.shared.0.borrow_mut().targets = std::mem::take(&mut publication.targets);
            self.targets = self.shared.take_targets(true);
            let listeners = self
                .targets
                .iter()
                .map(|target| target.listeners().count())
                .sum();
            let node_clones = publication.node_clones;
            self.publication = Some(publication);
            Sample {
                build,
                emit: start.elapsed(),
                nodes,
                listeners,
                builds,
                node_clones,
            }
        }

        /// Reads the GPUI window, for observing GPUI-owned state the harness does not
        /// model (for example its frame profiler). Like every harness call it runs in one GPUI
        /// update, which draws only a window that is already dirty.
        pub fn read_window<R>(&mut self, read: impl FnOnce(&gpui::Window) -> R) -> R {
            self.context.update(|window, _| read(window))
        }

        /// Live entries retained by the modeled publication and paint handoff.
        /// Counts entries rather than allocator capacity; the memory test also checks
        /// actual live heap bytes with the existing counting allocator.
        #[must_use]
        pub fn retained_entries(&self) -> usize {
            let shared = self.shared.0.borrow();
            let cached = self.context.read(|cx| {
                self.view
                    .read(cx)
                    .renderer
                    .a11y_cache
                    .snapshot
                    .as_ref()
                    .map_or(0, |snapshot| snapshot.entries.len())
            });
            cached
                + shared.targets.len()
                + self.targets.len()
                + self.publication.as_ref().map_or(0, |publication| {
                    publication.nodes.len() + publication.targets.len()
                })
        }
    }

    #[cfg(test)]
    mod cache_tests {
        use super::*;
        use crate::retained::a11y::{
            Snapshot,
            tests::{create, id},
        };
        use tansy_core::{
            Accessibility, AccessibilityLive, Batch, Kind, Length, NonNegative, Op, Overflow,
            PROTOCOL_VERSION, Props, Style,
        };

        type TestResult = Result<(), Box<dyn std::error::Error>>;

        fn batch(ops: Vec<Op>) -> Batch {
            Batch {
                version: PROTOCOL_VERSION,
                ops,
            }
        }

        fn check(harness: &mut Harness, builds: usize) {
            assert_eq!(harness.publish(true).builds, builds);
            let fresh = harness.context.read(|cx| {
                let surface = harness.view.read(cx);
                let key = surface
                    .renderer
                    .a11y_cache
                    .key
                    .unwrap_or_else(|| unreachable!("published cache key"));
                Snapshot::build(
                    &surface.tree,
                    &surface.renderer,
                    key.bounds,
                    f32::from_bits(key.scale),
                )
            });
            let fresh = fresh.publish(platform_id);
            let actual = harness
                .publication
                .as_ref()
                .unwrap_or_else(|| unreachable!("published frame"));
            assert_eq!(actual.nodes, fresh.nodes);
            assert_eq!(actual.roots, fresh.roots);
            assert_eq!(actual.focus, fresh.focus);
            let mut root = Node::new(Role::Window);
            actual.attach(&mut root);
            let mut nodes = actual.nodes.clone();
            nodes.push((accesskit::NodeId(0), root));
            let _consumer = accesskit_consumer::Tree::new(
                accesskit::TreeUpdate {
                    nodes,
                    tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
                    tree_id: accesskit::TreeId::ROOT,
                    focus: actual.focus.unwrap_or(accesskit::NodeId(0)),
                },
                true,
            );
        }

        fn platform_id(id: impl Into<actions::ActionTarget>) -> accesskit::NodeId {
            let mut hasher = std::hash::DefaultHasher::default();
            1_u64.hash(&mut hasher);
            id.into().hash(&mut hasher);
            accesskit::NodeId(hasher.finish())
        }

        fn native_fixture() -> Result<Batch, Box<dyn std::error::Error>> {
            let input = id(65_537);
            let overlay = id(65_536);
            let image = id(65_538);
            let mut ops = create(
                overlay.get(),
                Kind::View(Props {
                    press: true,
                    focusable: true,
                    pressed_style: Style {
                        width: Some(Length::Points(NonNegative::new(120.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    focus_style: Style {
                        height: Some(Length::Points(NonNegative::new(120.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(100.0)?)),
                        height: Some(Length::Points(NonNegative::new(100.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    hover_style: Style {
                        overflow: Some(Overflow::Hidden),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
                0,
            );
            ops.extend(create(input.get(), Kind::TextInput(Box::default()), 0));
            ops.extend(create(
                image.get(),
                Kind::Image(Box::new(tansy_core::ImageProps {
                    props: Props {
                        accessibility: Some(Box::new(tansy_core::Accessibility {
                            label: tansy_core::AccessibilityText::new("picture".into())?,
                            ..Default::default()
                        })),
                        ..Props::default()
                    },
                    source: tansy_core::ImageRequest {
                        request: tansy_core::ImageRequestId::new(1)?,
                        value: tansy_core::ImageSource::Bundle("a.png".into()),
                    }
                    .into(),
                    resize_mode: tansy_core::ResizeMode::Contain,
                    load_start: false,
                    load: false,
                    error: false,
                })),
                0,
            ));
            Ok(batch(ops))
        }

        fn label_patch(value: &str) -> Result<Batch, Box<dyn std::error::Error>> {
            Ok(batch(vec![Op::Patch {
                id: id(65_537),
                props: tansy_core::PropsPatch {
                    accessibility: Some(Box::new(tansy_core::Patch::Set(
                        tansy_core::Accessibility {
                            label: tansy_core::AccessibilityText::new(value.into())?,
                            ..Default::default()
                        },
                    ))),
                    ..Default::default()
                },
            }]))
        }

        #[test]
        fn changed_frames_move_nodes_and_only_quiet_frames_create_the_cache() -> TestResult {
            let mut harness = Harness::new()?;
            harness.apply(native_fixture()?)?;
            for value in ["first", "second", "third"] {
                harness.apply(label_patch(value)?)?;
                let sample = harness.publish(true);
                assert_eq!(sample.builds, 1);
                assert_eq!(sample.node_clones, 0);
                assert!(sample.nodes > 0);
                assert!(
                    harness.context.read(|cx| harness
                        .view
                        .read(cx)
                        .renderer
                        .a11y_cache
                        .snapshot
                        .is_none())
                );
            }
            let quiet = harness.publish(true);
            assert_eq!(quiet.builds, 1);
            assert_eq!(quiet.node_clones, quiet.nodes);
            assert!(
                harness.context.read(|cx| harness
                    .view
                    .read(cx)
                    .renderer
                    .a11y_cache
                    .snapshot
                    .is_some())
            );
            // Recreating the frame handoff must preserve renderer-owned reuse.
            harness.shared = SharedSnapshot::default();
            let cached = harness.publish(true);
            assert_eq!(cached.builds, 0);
            assert_eq!(cached.node_clones, cached.nodes);
            check(&mut harness, 0);
            // A dirty frame must also discard a previously populated cache.
            harness.apply(label_patch("changed")?)?;
            let changed = harness.publish(true);
            assert_eq!(changed.builds, 1);
            assert_eq!(changed.node_clones, 0);
            assert!(
                harness.context.read(|cx| harness
                    .view
                    .read(cx)
                    .renderer
                    .a11y_cache
                    .snapshot
                    .is_none())
            );
            check(&mut harness, 1);
            check(&mut harness, 0);
            Ok(())
        }

        #[test]
        fn cache_reuses_across_frame_handoffs_and_invalidates_all_native_inputs() -> TestResult {
            let mut harness = Harness::new()?;
            let input = id(65_537);
            let overlay = id(65_536);
            let image = id(65_538);
            harness.apply(native_fixture()?)?;
            check(&mut harness, 1);
            harness.apply(batch(vec![Op::Patch {
                id: input,
                props: tansy_core::PropsPatch {
                    accessibility: Some(Box::new(tansy_core::Patch::Set(
                        tansy_core::Accessibility {
                            label: tansy_core::AccessibilityText::new("editor".into())?,
                            ..Default::default()
                        },
                    ))),
                    ..Default::default()
                },
            }]))?;
            check(&mut harness, 1);
            harness.apply(batch(Vec::new()))?;
            check(&mut harness, 1);
            harness.shared = SharedSnapshot::default();
            harness.redraw();
            check(&mut harness, 0);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    assert!(
                        surface.renderer.pointer_moved(
                            &surface.tree,
                            gpui::point(gpui::px(10.0), gpui::px(10.0))
                        )
                    );
                });
            });
            harness.redraw();
            check(&mut harness, 1);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    assert!(
                        surface
                            .renderer
                            .press(&surface.tree, gpui::point(gpui::px(10.0), gpui::px(10.0)))
                    );
                });
            });
            harness.redraw();
            check(&mut harness, 1);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    surface.renderer.release(
                        &surface.tree,
                        gpui::point(gpui::px(10.0), gpui::px(10.0)),
                        true,
                    );
                    surface
                        .renderer
                        .change_focus(&surface.tree, Some(overlay), true);
                });
            });
            harness.redraw();
            check(&mut harness, 1);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    surface
                        .renderer
                        .change_focus(&surface.tree, Some(input), true);
                });
            });
            harness.redraw();
            check(&mut harness, 1);
            // Native edits do not advance the committed tree revision or require a
            // subscriber. The focused edit revision must invalidate independently.
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    surface.tree.edit_input(
                        input,
                        tansy_core::editing::EditCommand::Replace {
                            range: None,
                            text: "new value",
                        },
                    )
                })
            })?;
            harness.redraw();
            check(&mut harness, 1);
            check_geometry_inputs(&mut harness, image)
        }

        fn check_geometry_inputs(harness: &mut Harness, image: NodeId) -> TestResult {
            harness
                .context
                .simulate_resize(gpui::size(gpui::px(700.0), gpui::px(500.0)));
            harness.redraw();
            check(harness, 1);
            harness.context.simulate_scale_factor_change(3.0);
            harness.redraw();
            check(harness, 1);
            let ready = crate::retained::image::ReadyImage::from_bgra(2, 2, vec![255; 16])?;
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    assert!(surface.renderer.set_ready_image(image, ready));
                });
            });
            harness.redraw();
            check(harness, 1);
            harness.redraw();
            check(harness, 1);
            check(harness, 0);
            Ok(())
        }

        #[test]
        fn editable_patches_rebuild_cached_input_semantics() -> TestResult {
            for multiline in [false, true] {
                let input = id(65_536);
                let mut harness = Harness::new()?;
                let props = tansy_core::TextInputProps {
                    multiline: multiline
                        .then(|| {
                            tansy_core::Multiline::new(tansy_core::InputEnter::Newline, 1, None)
                        })
                        .transpose()?,
                    ..tansy_core::TextInputProps::default()
                };
                harness.apply(batch(create(
                    input.get(),
                    Kind::TextInput(Box::new(props)),
                    0,
                )))?;
                harness.redraw();
                check(&mut harness, 1);
                check(&mut harness, 1);
                check(&mut harness, 0);
                for editable in [false, true] {
                    harness.apply(batch(vec![Op::Patch {
                        id: input,
                        props: tansy_core::PropsPatch {
                            input: Some(Box::new(tansy_core::TextInputPatch {
                                editable: tansy_core::Patch::Set(editable),
                                ..tansy_core::TextInputPatch::default()
                            })),
                            ..tansy_core::PropsPatch::default()
                        },
                    }]))?;
                    harness.redraw();
                    check(&mut harness, 1);
                    check(&mut harness, 1);
                    check(&mut harness, 0);
                    let node = harness
                        .publication
                        .as_ref()
                        .ok_or("publication")?
                        .nodes
                        .iter()
                        .find(|(node, _)| *node == platform_id(input))
                        .ok_or("published input")?;
                    assert_eq!(node.1.is_read_only(), !editable);
                }
            }
            Ok(())
        }

        /// The numeric value the latest publication carries for `node`.
        fn published_value(harness: &Harness, node: NodeId) -> Option<f64> {
            harness
                .publication
                .as_ref()
                .and_then(|publication| {
                    publication
                        .nodes
                        .iter()
                        .find(|(platform, _)| *platform == platform_id(node))
                })
                .and_then(|(_, published)| published.numeric_value())
        }

        /// Draws a frame after a native slider change and checks that the cached
        /// publication carries `value` without a rebuild.
        fn check_value(harness: &mut Harness, slider: NodeId, value: f64) {
            harness.redraw();
            check(harness, 0);
            assert_eq!(published_value(harness, slider), Some(value));
        }

        #[test]
        fn cached_snapshots_carry_the_value_after_a_drag_a_key_and_an_action() -> TestResult {
            let slider = id(65_536);
            let mut harness = Harness::new()?;
            let mut props = tansy_core::SliderProps {
                max: 100.0,
                step: 10.0,
                ..tansy_core::SliderProps::default()
            };
            *props.props.style = Style {
                width: Some(Length::Points(NonNegative::new(200.0)?)),
                height: Some(Length::Points(NonNegative::new(20.0)?)),
                ..Style::default()
            };
            harness.apply(batch(create(
                slider.get(),
                Kind::Slider(Box::new(props)),
                0,
            )))?;
            check(&mut harness, 1);
            harness.redraw();
            check(&mut harness, 1);
            check(&mut harness, 0);
            assert_eq!(published_value(&harness, slider), Some(0.0));
            // The thumb centre travels from x 10 to x 190: x 100 is 50, x 150 snaps to 80.
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    let Surface { tree, renderer, .. } = surface;
                    assert!(
                        renderer.press_slider(tree, gpui::point(gpui::px(100.0), gpui::px(10.0)))
                    );
                });
            });
            check_value(&mut harness, slider, 50.0);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    let Surface { tree, renderer, .. } = surface;
                    assert!(
                        renderer.drag_slider(tree, gpui::point(gpui::px(150.0), gpui::px(10.0)))
                    );
                    renderer.end_slider_drag(tree);
                });
            });
            check_value(&mut harness, slider, 80.0);
            // Focus is in the cache key, so moving it rebuilds once; the key then only
            // refreshes the value.
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    let Surface { tree, renderer, .. } = surface;
                    renderer.change_focus(tree, Some(slider), true);
                });
            });
            harness.redraw();
            check(&mut harness, 1);
            check(&mut harness, 1);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    let Surface { tree, renderer, .. } = surface;
                    assert!(renderer.slider_key(tree, "right", tansy_core::Modifiers::default()));
                });
            });
            check_value(&mut harness, slider, 90.0);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    let Surface { tree, renderer, .. } = surface;
                    assert!(renderer.accessibility_action(
                        tree,
                        slider,
                        actions::AccessibilityAction::SetValue(21.0),
                    ));
                });
            });
            check_value(&mut harness, slider, 20.0);
            // A frame with no change reuses the refreshed cache as it is.
            check(&mut harness, 0);
            assert_eq!(published_value(&harness, slider), Some(20.0));
            Ok(())
        }

        const SLIDER_LIST: u64 = 65_536;
        const SLIDER_ROW: u64 = 70_000;
        const FAR_SLIDER: u64 = 80_000;

        fn estimated_slider_fixture(nested: bool, disabled: bool) -> TestResultBatch {
            let mut ops = create(
                SLIDER_LIST,
                Kind::View(Props {
                    list: Some(Box::new(tansy_core::ListConfig {
                        outline: false,
                        row_metadata: tansy_core::ListMetadata::default(),
                        axis: tansy_core::ListAxis::Vertical,
                        extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(20.0)?),
                        overscan: Some(tansy_core::Overscan::new(0.0)?),
                        reorder: false,
                        selection: None,
                        windowed: false,
                    })),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(200.0)?)),
                        height: Some(Length::Points(NonNegative::new(100.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
                0,
            );
            for row in 0..1_000 {
                let kind = if nested {
                    Kind::View(Props::default())
                } else {
                    estimated_slider_kind(disabled)
                };
                ops.extend(create(SLIDER_ROW + row, kind, SLIDER_LIST));
            }
            if nested {
                ops.extend(create(
                    FAR_SLIDER,
                    estimated_slider_kind(disabled),
                    SLIDER_ROW + 900,
                ));
            }
            Ok(batch(ops))
        }

        type TestResultBatch = Result<Batch, Box<dyn std::error::Error>>;

        fn estimated_slider_kind(disabled: bool) -> Kind {
            Kind::Slider(Box::new(tansy_core::SliderProps {
                props: Props {
                    press: true,
                    focusable: true,
                    ..Props::default()
                },
                max: 100.0,
                step: 10.0,
                default_value: Some(30.0),
                value_change: true,
                slide: true,
                disabled,
                ..tansy_core::SliderProps::default()
            }))
        }

        fn estimated_action(
            harness: &mut Harness,
            target: u64,
            action: actions::AccessibilityAction,
        ) {
            let surface = harness.view.downgrade();
            harness.context.update(|window, cx| {
                crate::application::accessibility_action(&surface, id(target), action, window, cx);
            });
            harness.redraw();
        }

        fn published_node(harness: &Harness, target: u64) -> &Node {
            &harness
                .publication
                .as_ref()
                .unwrap_or_else(|| unreachable!("published frame"))
                .nodes
                .iter()
                .find(|(platform, _)| *platform == platform_id(id(target)))
                .unwrap_or_else(|| unreachable!("published target {target}"))
                .1
        }

        fn assert_row_is_estimated(harness: &Harness, row: u64) {
            harness.context.read(|cx| {
                let surface = harness.view.read(cx);
                let slot = surface
                    .renderer
                    .nodes
                    .slot(id(SLIDER_LIST))
                    .unwrap_or_else(|| unreachable!("list has derived state"));
                let rows = surface.renderer.accessible_rows(
                    &surface.tree,
                    slot,
                    Some(id(SLIDER_ROW + 900)),
                );
                let published = rows
                    .rows
                    .iter()
                    .find(|entry| entry.id == id(row))
                    .unwrap_or_else(|| unreachable!("published row"));
                assert!(matches!(
                    published.layout,
                    crate::retained::list::RowGeometry::Estimated(_)
                ));
            });
        }

        fn check_estimated_semantics(published: &Node, role: Role, disabled: bool) {
            assert_eq!(published.role(), role);
            assert_eq!(published.numeric_value(), Some(30.0));
            assert_eq!(published.min_numeric_value(), Some(0.0));
            assert_eq!(published.max_numeric_value(), Some(100.0));
            assert_eq!(published.numeric_value_step(), Some(10.0));
            assert_eq!(published.numeric_value_jump(), Some(10.0));
            assert_eq!(
                published.orientation(),
                Some(accesskit::Orientation::Horizontal)
            );
            assert_eq!(published.is_disabled(), disabled);
            assert!(!published.supports_action(accesskit::Action::Click));
            for action in [
                accesskit::Action::Increment,
                accesskit::Action::Decrement,
                accesskit::Action::SetValue,
            ] {
                assert_eq!(published.supports_action(action), !disabled);
            }
        }

        fn check_estimated_slider(nested: bool, disabled: bool) -> TestResult {
            let mut harness = Harness::new()?;
            let events = Rc::new(std::cell::RefCell::new(Vec::new()));
            let recorded = Rc::clone(&events);
            harness.context.update(|_, cx| {
                harness.view.update(cx, |surface, _| {
                    surface.event = Rc::new(move |event| recorded.borrow_mut().push(event));
                });
            });
            harness.apply(estimated_slider_fixture(nested, disabled)?)?;
            let target = if nested { FAR_SLIDER } else { SLIDER_ROW + 900 };
            estimated_action(&mut harness, target, actions::AccessibilityAction::Focus);
            estimated_action(
                &mut harness,
                SLIDER_ROW,
                actions::AccessibilityAction::ScrollIntoView,
            );
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            harness.context.read(|cx| {
                let surface = harness.view.read(cx);
                assert_eq!(surface.renderer.focus.target, Some(id(target)));
                assert_eq!(
                    surface
                        .renderer
                        .logical_scroll_offset(id(SLIDER_LIST))
                        .map(|offset| offset.y),
                    Some(0.0)
                );
                let snapshot = surface
                    .renderer
                    .a11y_cache
                    .snapshot
                    .as_ref()
                    .unwrap_or_else(|| unreachable!("quiet cache"));
                assert!(snapshot.entries.iter().any(|entry| entry.id == id(target)));
            });
            assert_row_is_estimated(&harness, SLIDER_ROW + 900);
            check_estimated_semantics(
                published_node(&harness, target),
                if nested { Role::Slider } else { Role::ListItem },
                disabled,
            );
            events.borrow_mut().clear();
            estimated_action(
                &mut harness,
                target,
                actions::AccessibilityAction::Increment,
            );
            check_value(&mut harness, id(target), if disabled { 30.0 } else { 40.0 });
            if disabled {
                assert!(events.borrow().is_empty());
            } else {
                let events = events.borrow();
                assert_eq!(events.len(), 1);
                let event = events
                    .first()
                    .unwrap_or_else(|| unreachable!("one value change"));
                assert_eq!(event.node, id(target));
                let tansy_core::EventKind::ValueChange(change) = &event.kind else {
                    unreachable!("only value_change is posted");
                };
                assert!((change.value() - 40.0).abs() < f64::EPSILON);
                assert!(!change.sync());
            }
            if !nested {
                check_estimated_neighbours(&mut harness, disabled);
            }
            Ok(())
        }

        fn check_estimated_neighbours(harness: &mut Harness, disabled: bool) {
            // Row 5 is the trailing neighbour, outside the layout window.
            let neighbour = SLIDER_ROW + 5;
            assert_row_is_estimated(harness, neighbour);
            assert_eq!(published_node(harness, neighbour).role(), Role::ListItem);
            estimated_action(harness, neighbour, actions::AccessibilityAction::Increment);
            check_value(harness, id(neighbour), if disabled { 30.0 } else { 40.0 });
            // Scroll so row 19 becomes the leading neighbour.
            estimated_action(
                harness,
                SLIDER_ROW + 24,
                actions::AccessibilityAction::ScrollIntoView,
            );
            check(harness, 1);
            check(harness, 1);
            let leading = SLIDER_ROW + 19;
            assert_row_is_estimated(harness, leading);
            assert_eq!(published_node(harness, leading).role(), Role::ListItem);
            estimated_action(harness, leading, actions::AccessibilityAction::Increment);
            check_value(harness, id(leading), if disabled { 30.0 } else { 40.0 });
        }

        #[test]
        fn far_focused_slider_child_publishes_semantics_and_refreshes_without_rebuilding()
        -> TestResult {
            check_estimated_slider(true, false)
        }

        #[test]
        fn disabled_far_focused_slider_child_never_advertises_or_serves_adjustment() -> TestResult {
            check_estimated_slider(true, true)
        }

        #[test]
        fn slider_rows_include_far_focus_and_both_estimated_neighbours_in_value_refresh()
        -> TestResult {
            check_estimated_slider(false, false)
        }

        /// The `max_numeric_value` the latest publication carries for `node`.
        fn published_max(harness: &Harness, node: NodeId) -> Option<f64> {
            harness
                .publication
                .as_ref()
                .and_then(|publication| {
                    publication
                        .nodes
                        .iter()
                        .find(|(platform, _)| *platform == platform_id(node))
                })
                .and_then(|(_, published)| published.max_numeric_value())
        }

        #[test]
        fn commits_that_change_a_slider_rebuild_its_published_semantics() -> TestResult {
            let slider = id(65_536);
            let mut harness = Harness::new()?;
            let props = tansy_core::SliderProps {
                max: 100.0,
                step: 10.0,
                value: Some(80.0),
                ..tansy_core::SliderProps::default()
            };
            harness.apply(batch(create(
                slider.get(),
                Kind::Slider(Box::new(props)),
                0,
            )))?;
            check(&mut harness, 1);
            harness.redraw();
            check(&mut harness, 1);
            check(&mut harness, 0);
            assert_eq!(published_value(&harness, slider), Some(80.0));
            // A range patch re-snaps the live value; only the slider flag reports it.
            harness.apply(batch(vec![Op::Patch {
                id: slider,
                props: tansy_core::PropsPatch {
                    slider: Some(Box::new(tansy_core::SliderPatch {
                        max: tansy_core::Patch::Set(50.0),
                        ..tansy_core::SliderPatch::default()
                    })),
                    ..tansy_core::PropsPatch::default()
                },
            }]))?;
            check(&mut harness, 1);
            assert_eq!(published_max(&harness, slider), Some(50.0));
            assert_eq!(published_value(&harness, slider), Some(50.0));
            // An acknowledged controlled request changes only the live value.
            harness.apply(batch(vec![Op::SetSliderValue(Box::new(
                tansy_core::SliderValueRequest::new(slider, 1, 20.0)?,
            ))]))?;
            check(&mut harness, 1);
            assert_eq!(published_value(&harness, slider), Some(20.0));
            Ok(())
        }

        #[test]
        fn a_cached_snapshot_whose_slider_is_gone_is_not_refreshed_in_place() -> TestResult {
            let slider = id(65_536);
            let mut harness = Harness::new()?;
            harness.apply(batch(create(slider.get(), Kind::Slider(Box::default()), 0)))?;
            check(&mut harness, 1);
            harness.redraw();
            check(&mut harness, 1);
            check(&mut harness, 0);
            harness.context.update(|_, cx| -> TestResult {
                harness.view.update(cx, |surface, _| -> TestResult {
                    let Surface { tree, renderer, .. } = surface;
                    let Some(snapshot) = renderer.a11y_cache.snapshot.as_ref() else {
                        unreachable!("published snapshot is cached");
                    };
                    assert!(snapshot.native_values_live(tree));
                    // Straight to core, bypassing the renderer: the guard must not rely
                    // on a commit having invalidated the cache key.
                    tree.apply(batch(vec![
                        Op::Remove {
                            parent: id(0),
                            child: slider,
                        },
                        Op::Destroy { id: slider },
                    ]))?;
                    assert!(!snapshot.native_values_live(tree));
                    Ok(())
                })
            })?;
            Ok(())
        }

        #[test]
        fn cache_invalidates_commits_scroll_and_native_list_windows() -> TestResult {
            for name in ["scroll", "list"] {
                let mut harness = Harness::new()?;
                let shape = crate::shapes::accessibility_shape(name)?;
                for batch in shape.batches {
                    harness.apply(batch)?;
                }
                check(&mut harness, 1);
                harness.redraw();
                check(&mut harness, 1);
                check(&mut harness, 0);
                assert!(harness.scroll(-400.0));
                check(&mut harness, 1);
                harness.apply(crate::shapes::relabel(shape.label, "updated"))?;
                check(&mut harness, 1);
                harness.redraw();
                check(&mut harness, 1);
                check(&mut harness, 0);
            }
            Ok(())
        }

        fn tooltip_patch(tooltip: Option<&str>) -> Result<Batch, Box<dyn std::error::Error>> {
            let accessibility = match tooltip {
                Some(tooltip) => tansy_core::Patch::Set(tansy_core::Accessibility {
                    tooltip: tansy_core::AccessibilityText::new(tooltip.into())?,
                    ..Default::default()
                }),
                None => tansy_core::Patch::Reset,
            };
            Ok(batch(vec![Op::Patch {
                id: id(65_536),
                props: tansy_core::PropsPatch {
                    accessibility: Some(Box::new(accessibility)),
                    ..Default::default()
                },
            }]))
        }

        /// A tooltip-only change still takes the renderer's accessibility-only fast
        /// path; the commit must invalidate the snapshot anyway, and the quiet frames
        /// after it must reuse a cache that carries the new name.
        #[test]
        fn a_tooltip_only_patch_rebuilds_the_cached_snapshot() -> TestResult {
            let mut harness = Harness::new()?;
            harness.apply(native_fixture()?)?;
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            // The pressable overlay has no content, so its tooltip is its name.
            for tooltip in [Some("Bold"), Some("Italic"), None] {
                harness.apply(tooltip_patch(tooltip)?)?;
                check(&mut harness, 1);
                assert_eq!(published_node(&harness, 65_536).label(), tooltip);
                check(&mut harness, 1);
                check(&mut harness, 0);
                assert_eq!(published_node(&harness, 65_536).label(), tooltip);
            }
            Ok(())
        }

        #[test]
        fn live_only_patches_rebuild_the_cached_snapshot() -> TestResult {
            let mut harness = Harness::new()?;
            harness.apply(native_fixture()?)?;
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for (live, expected) in [
                (Some(AccessibilityLive::Polite), accesskit::Live::Polite),
                (
                    Some(AccessibilityLive::Assertive),
                    accesskit::Live::Assertive,
                ),
                (None, accesskit::Live::Off),
            ] {
                harness.context.update(|_, cx| -> TestResult {
                    harness.view.update(cx, |surface, cx| -> TestResult {
                        let before = surface.renderer.counters();
                        let generation = surface.renderer.layout.generation();
                        surface.apply(
                            batch(vec![Op::Patch {
                                id: id(65_536),
                                props: tansy_core::PropsPatch {
                                    accessibility: Some(Box::new(tansy_core::Patch::Set(
                                        Accessibility {
                                            live,
                                            ..Default::default()
                                        },
                                    ))),
                                    ..Default::default()
                                },
                            }]),
                            cx,
                        )?;
                        assert!(surface.renderer.a11y_dirty);
                        assert!(!surface.renderer.layout_dirty());
                        assert_eq!(surface.renderer.layout.generation(), generation);
                        assert_eq!(
                            surface.renderer.counters() - before,
                            super::super::super::Counters::default()
                        );
                        Ok(())
                    })
                })?;
                check(&mut harness, 1);
                assert_eq!(published_node(&harness, 65_536).live(), Some(expected));
                check(&mut harness, 1);
                check(&mut harness, 0);
                assert_eq!(published_node(&harness, 65_536).live(), Some(expected));
            }
            Ok(())
        }

        #[test]
        fn focus_group_only_patches_rebuild_only_the_cached_snapshot() -> TestResult {
            use tansy_core::{FocusGroup, FocusGroupActivation, FocusGroupOrientation, Patch};

            let mut harness = Harness::new()?;
            harness.apply(native_fixture()?)?;
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for (orientation, expected) in [
                (
                    Some(FocusGroupOrientation::Horizontal),
                    Some(accesskit::Orientation::Horizontal),
                ),
                (
                    Some(FocusGroupOrientation::Vertical),
                    Some(accesskit::Orientation::Vertical),
                ),
                (Some(FocusGroupOrientation::Both), None),
                (
                    Some(FocusGroupOrientation::Horizontal),
                    Some(accesskit::Orientation::Horizontal),
                ),
                (None, None),
            ] {
                let patch = batch(vec![Op::Patch {
                    id: id(65_536),
                    props: tansy_core::PropsPatch {
                        view: tansy_core::ViewPatch {
                            focus_group: orientation.map_or(Patch::Reset, |orientation| {
                                Patch::Set(FocusGroup::new(
                                    orientation,
                                    true,
                                    FocusGroupActivation::Manual,
                                ))
                            }),
                            ..tansy_core::ViewPatch::default()
                        }
                        .into(),
                        ..Default::default()
                    },
                }]);
                harness.context.update(|_, cx| -> TestResult {
                    harness.view.update(cx, |surface, cx| -> TestResult {
                        let before = surface.renderer.counters();
                        let generation = surface.renderer.layout.generation();
                        assert!(!surface.renderer.layout_dirty());
                        surface.apply(patch, cx)?;
                        assert!(surface.renderer.a11y_dirty);
                        assert!(!surface.renderer.layout_dirty());
                        assert_eq!(surface.renderer.layout.generation(), generation);
                        assert_eq!(
                            surface.renderer.counters() - before,
                            super::super::super::Counters::default()
                        );
                        Ok(())
                    })
                })?;
                check(&mut harness, 1);
                assert_eq!(published_node(&harness, 65_536).orientation(), expected);
                check(&mut harness, 1);
                check(&mut harness, 0);
                assert_eq!(published_node(&harness, 65_536).orientation(), expected);
            }
            Ok(())
        }

        /// A value-only commit uses the production surface's accessibility fast path.
        #[test]
        fn a_value_only_patch_rebuilds_only_the_cached_snapshot() -> TestResult {
            let mut harness = Harness::new()?;
            harness.apply(native_fixture()?)?;
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for value in [Some("Medium"), Some("Large"), None] {
                let declaration = tansy_core::Accessibility {
                    role: Some(tansy_core::AccessibilityRole::ComboBox),
                    label: tansy_core::AccessibilityText::new("Size".into())?,
                    value: value
                        .map(|value| tansy_core::AccessibilityText::new(value.into()))
                        .transpose()?
                        .flatten()
                        .map(tansy_core::AccessibilityValue::text),
                    ..Default::default()
                };
                let patch = batch(vec![Op::Patch {
                    id: id(65_536),
                    props: tansy_core::PropsPatch {
                        accessibility: Some(Box::new(tansy_core::Patch::Set(declaration))),
                        ..Default::default()
                    },
                }]);
                harness.context.update(|_, cx| -> TestResult {
                    harness.view.update(cx, |surface, cx| -> TestResult {
                        let before = surface.renderer.counters();
                        let generation = surface.renderer.layout.generation();
                        assert!(!surface.renderer.layout_dirty());
                        surface.apply(patch, cx)?;
                        assert!(surface.renderer.a11y_dirty);
                        assert!(!surface.renderer.layout_dirty());
                        assert_eq!(surface.renderer.layout.generation(), generation);
                        // No style conversion, paint, layout writes or text work.
                        assert_eq!(
                            surface.renderer.counters() - before,
                            super::super::super::Counters::default()
                        );
                        Ok(())
                    })
                })?;
                check(&mut harness, 1);
                assert_eq!(published_node(&harness, 65_536).value(), value);
                check(&mut harness, 1);
                check(&mut harness, 0);
                assert_eq!(published_node(&harness, 65_536).value(), value);
            }
            Ok(())
        }

        /// A value-only commit uses the production surface's accessibility fast path.
        #[test]
        fn a_numeric_only_patch_rebuilds_only_the_cached_snapshot() -> TestResult {
            let mut harness = Harness::new()?;
            harness.apply(native_fixture()?)?;
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for value in [Some(0.0), Some(0.4), Some(1.0), None] {
                let declaration = tansy_core::Accessibility {
                    role: Some(tansy_core::AccessibilityRole::ProgressBar),
                    label: tansy_core::AccessibilityText::new("Size".into())?,
                    value: match value {
                        Some(now) => tansy_core::AccessibilityValue::new(
                            None,
                            Some(now),
                            Some(0.0),
                            Some(1.0),
                        )?,
                        None => None,
                    },
                    ..Default::default()
                };
                let patch = batch(vec![Op::Patch {
                    id: id(65_536),
                    props: tansy_core::PropsPatch {
                        accessibility: Some(Box::new(tansy_core::Patch::Set(declaration))),
                        ..Default::default()
                    },
                }]);
                harness.context.update(|_, cx| -> TestResult {
                    harness.view.update(cx, |surface, cx| -> TestResult {
                        let before = surface.renderer.counters();
                        let generation = surface.renderer.layout.generation();
                        assert!(!surface.renderer.layout_dirty());
                        surface.apply(patch, cx)?;
                        assert!(surface.renderer.a11y_dirty);
                        assert!(!surface.renderer.layout_dirty());
                        assert_eq!(surface.renderer.layout.generation(), generation);
                        // No style conversion, paint, layout writes or text work.
                        assert_eq!(
                            surface.renderer.counters() - before,
                            super::super::super::Counters::default()
                        );
                        Ok(())
                    })
                })?;
                check(&mut harness, 1);
                assert_eq!(published_node(&harness, 65_536).numeric_value(), value);
                check(&mut harness, 1);
                check(&mut harness, 0);
                assert_eq!(published_node(&harness, 65_536).numeric_value(), value);
            }
            Ok(())
        }

        #[test]
        fn combobox_rows_without_layout_publish_declared_values() -> TestResult {
            let mut harness = Harness::new()?;
            let mut fixture = estimated_slider_fixture(false, false)?;
            fixture.ops.truncate(2);
            for row in 0..1_000 {
                fixture.ops.extend(create(
                    SLIDER_ROW + row,
                    Kind::View(Props {
                        press: true,
                        focusable: true,
                        accessibility: Some(Box::new(tansy_core::Accessibility {
                            role: Some(tansy_core::AccessibilityRole::ComboBox),
                            label: tansy_core::AccessibilityText::new("Size".into())?,
                            value: tansy_core::AccessibilityText::new("Medium".into())?
                                .map(tansy_core::AccessibilityValue::text),
                            ..Default::default()
                        })),
                        ..Props::default()
                    }),
                    SLIDER_LIST,
                ));
            }
            harness.apply(fixture)?;
            estimated_action(
                &mut harness,
                SLIDER_ROW + 900,
                actions::AccessibilityAction::Focus,
            );
            estimated_action(
                &mut harness,
                SLIDER_ROW,
                actions::AccessibilityAction::ScrollIntoView,
            );
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for row in [0, 5, 900] {
                if row != 0 {
                    assert_row_is_estimated(&harness, SLIDER_ROW + row);
                }
                let published = published_node(&harness, SLIDER_ROW + row);
                assert_eq!(published.role(), Role::ComboBox);
                assert_eq!(published.label(), Some("Size"));
                assert_eq!(published.value(), Some("Medium"));
                assert!(published.supports_action(accesskit::Action::Click));
                assert!(published.children().is_empty());
            }
            Ok(())
        }

        #[test]
        fn progress_rows_without_layout_publish_numeric_values() -> TestResult {
            let mut harness = Harness::new()?;
            let mut fixture = estimated_slider_fixture(false, false)?;
            fixture.ops.truncate(2);
            for row in 0..1_000 {
                fixture.ops.extend(create(
                    SLIDER_ROW + row,
                    Kind::View(Props {
                        press: true,
                        focusable: true,
                        accessibility: Some(Box::new(tansy_core::Accessibility {
                            role: Some(tansy_core::AccessibilityRole::ProgressBar),
                            label: tansy_core::AccessibilityText::new("Size".into())?,
                            value: tansy_core::AccessibilityValue::new(
                                tansy_core::AccessibilityText::new("Ignored".into())?,
                                Some(0.4),
                                Some(0.0),
                                Some(1.0),
                            )?,
                            ..Default::default()
                        })),
                        ..Props::default()
                    }),
                    SLIDER_LIST,
                ));
            }
            harness.apply(fixture)?;
            estimated_action(
                &mut harness,
                SLIDER_ROW + 900,
                actions::AccessibilityAction::Focus,
            );
            estimated_action(
                &mut harness,
                SLIDER_ROW,
                actions::AccessibilityAction::ScrollIntoView,
            );
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for row in [0, 5, 900] {
                if row != 0 {
                    assert_row_is_estimated(&harness, SLIDER_ROW + row);
                }
                let published = published_node(&harness, SLIDER_ROW + row);
                assert_eq!(published.role(), Role::ProgressIndicator);
                assert_eq!(published.label(), Some("Size"));
                assert_eq!(published.value(), None);
                assert_eq!(published.numeric_value(), Some(0.4));
                assert_eq!(published.min_numeric_value(), Some(0.0));
                assert_eq!(published.max_numeric_value(), Some(1.0));
                assert!(published.supports_action(accesskit::Action::Click));
                assert!(published.children().is_empty());
            }
            Ok(())
        }

        fn tooltip_row(tooltip: &str, focusable: bool) -> Result<Kind, Box<dyn std::error::Error>> {
            Ok(Kind::View(Props {
                focusable,
                accessibility: Some(Box::new(tansy_core::Accessibility {
                    tooltip: tansy_core::AccessibilityText::new(tooltip.into())?,
                    ..Default::default()
                })),
                ..Props::default()
            }))
        }

        /// Rows without layout follow the same rule from core state: a row with no
        /// text is named by its tooltip, and one with text is named by its summary
        /// and described by its tooltip, as its realized form is described.
        #[test]
        fn list_rows_without_layout_publish_their_tooltips() -> TestResult {
            let mut harness = Harness::new()?;
            let mut fixture = estimated_slider_fixture(false, false)?;
            // Keep only the list itself (its create and append) from the slider fixture.
            fixture.ops.truncate(2);
            for row in 0..1_000 {
                let kind = match row {
                    0 => tooltip_row("Zero tip", false)?,
                    5 => tooltip_row("Icon row", false)?,
                    900 => tooltip_row("Far tip", true)?,
                    _ => Kind::View(Props::default()),
                };
                fixture
                    .ops
                    .extend(create(SLIDER_ROW + row, kind, SLIDER_LIST));
            }
            for (row, content) in [(0, "Zero"), (900, "Far")] {
                let paragraph = 90_000 + 2 * row;
                fixture.ops.extend(create(
                    paragraph,
                    Kind::Text(Props::default()),
                    SLIDER_ROW + row,
                ));
                fixture
                    .ops
                    .extend(create(paragraph + 1, Kind::Raw(content.into()), paragraph));
            }
            harness.apply(fixture)?;
            estimated_action(
                &mut harness,
                SLIDER_ROW + 900,
                actions::AccessibilityAction::Focus,
            );
            estimated_action(
                &mut harness,
                SLIDER_ROW,
                actions::AccessibilityAction::ScrollIntoView,
            );
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            for row in [5, 900] {
                assert_row_is_estimated(&harness, SLIDER_ROW + row);
            }
            let read = |row: u64| {
                let published = published_node(&harness, SLIDER_ROW + row);
                assert_eq!(published.role(), Role::ListItem, "{row}");
                (published.label(), published.description())
            };
            assert_eq!(read(5), (Some("Icon row"), None));
            assert_eq!(read(900), (Some("Far"), Some("Far tip")));
            // The realized row publishes its text as a child, which carries the name.
            assert_eq!(read(0), (None, Some("Zero tip")));
            Ok(())
        }
    }
}

/// Reusable bounded summary traversal storage for one menu scan.
pub(super) use lists::PrefixSearch;

/// Menu search uses the same declared name or bounded subtree text as list rows.
pub(super) fn navigation_name_matches<'tree>(
    tree: &'tree Tree,
    node: tansy_core::NodeRef<'tree>,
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
