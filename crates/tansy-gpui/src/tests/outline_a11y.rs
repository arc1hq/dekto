//! Outline accessibility (O-A1): an outline list publishes `Tree` over `TreeItem`
//! rows, mounted declared rows publish level and (for branches only) expansion,
//! placeholders publish neither, and Expand/Collapse post ordered `disclosure`
//! intents through the O-N1 posting path. Assertions read the consumer tree.
use super::{AccessibilityAction, Snapshot, actions::ActionTarget};
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{
    Bounds, Entity, TestAppContext, VisualTestContext,
    accesskit::{self, Action, Role},
};
use std::{cell::RefCell, error::Error, rc::Rc};
use tansy_core::{
    Accessibility, AccessibilityState, AccessibilityText, Batch, Disclosure, DisclosureAction,
    DisclosureInput, Event, EventKind, ItemExtent, Kind, Length, ListAxis, ListConfig, ListExtent,
    ListMetadata, ListRowsRequest, ListRun, ListSelectionRequest, ListSplice, NodeId, NonNegative,
    Op, OutlineRow, Patch, Props, PropsPatch, SelectionConfig, SelectionHighlight, SelectionMode,
    SelectionRange, Style, Tree,
};

type TestResult = Result<(), Box<dyn Error>>;

const LIST: u64 = 65_536;
const FIRST: u64 = 70_000;
/// Mounted rows: an expanded root, a collapsed branch, a leaf that also declares a
/// contradictory `expanded`, and a wrapper without an outline declaration.
const BRANCH_OPEN: u64 = FIRST;
const BRANCH_SHUT: u64 = FIRST + 1;
const LEAF: u64 = FIRST + 2;
const UNDECLARED: u64 = FIRST + 3;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(NonNegative::new(value).unwrap_or_else(|error| unreachable!("{error}")))
}

/// 20-point rows in a 100-point viewport: rows 0..5 are in view and row 5 is the
/// published neighbour. A windowed list mounts rows 0..4, so rows 4 and 5 publish as
/// placeholders; a plain list mounts every row and publishes row 5 without layout.
#[derive(Clone, Copy)]
struct Fixture {
    outline: bool,
    windowed: bool,
    count: u32,
}

impl Fixture {
    fn mounted(self) -> u32 {
        if self.windowed { 4 } else { self.count }
    }

    fn declaration(self, row: u32) -> Result<Option<OutlineRow>, Box<dyn Error>> {
        if !self.outline {
            return Ok(None);
        }
        Ok(match row {
            0 => Some(OutlineRow::new(1, true, true)?),
            1 => Some(OutlineRow::new(2, true, false)?),
            2 => Some(OutlineRow::new(3, false, false)?),
            3 => None,
            _ => Some(OutlineRow::new(2, false, false)?),
        })
    }

    fn row(self, row: u32) -> Result<Props, Box<dyn Error>> {
        let accessibility = match row {
            1 => Some(Box::new(Accessibility {
                label: AccessibilityText::new("Beta".to_owned())?,
                ..Accessibility::default()
            })),
            // Native outline authority replaces this on a declared leaf.
            2 => Some(Box::new(Accessibility {
                label: AccessibilityText::new("Gamma".to_owned())?,
                state: AccessibilityState {
                    expanded: Some(true),
                    ..AccessibilityState::default()
                },
                ..Accessibility::default()
            })),
            _ => None,
        };
        Ok(Props {
            accessibility,
            view: tansy_core::ViewDeclarations {
                outline_row: self.declaration(row)?,
                ..tansy_core::ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        })
    }

    fn ops(self) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut ops = vec![
            Op::Create {
                id: id(LIST),
                kind: Kind::View(Props {
                    focusable: true,
                    style: Style {
                        width: Some(points(100.0)),
                        height: Some(points(100.0)),
                        ..Style::default()
                    }
                    .into(),
                    list: Some(Box::new(ListConfig {
                        outline: self.outline,
                        axis: ListAxis::Vertical,
                        reorder: false,
                        selection: Some(SelectionConfig {
                            mode: SelectionMode::Multiple,
                            allow_empty: true,
                            highlight: SelectionHighlight::Native,
                        }),
                        windowed: self.windowed,
                        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                        overscan: Some(tansy_core::Overscan::new(0.0)?),
                        row_metadata: ListMetadata::default(),
                    })),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: id(LIST),
            },
        ];
        for row in 0..self.mounted() {
            ops.extend([
                Op::Create {
                    id: id(FIRST + u64::from(row)),
                    kind: Kind::View(self.row(row)?),
                },
                Op::Append {
                    parent: id(LIST),
                    child: id(FIRST + u64::from(row)),
                },
            ]);
        }
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            self.count,
            vec![ListRun {
                start: 0,
                count: self.mounted(),
            }]
            .into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: self.count,
            }]
            .into(),
        )?)));
        Ok(ops)
    }
}

const WINDOWED: Fixture = Fixture {
    outline: true,
    windowed: true,
    count: 1_000,
};

const PLAIN: Fixture = Fixture {
    outline: true,
    windowed: false,
    count: 40,
};

type Events = Rc<RefCell<Vec<Event>>>;

fn with_list(
    fixture: Fixture,
    test: impl FnOnce(&mut VisualTestContext, &Entity<Surface>, &Events) -> TestResult,
) -> TestResult {
    let events: Events = Rc::default();
    let sink = Rc::clone(&events);
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        window.set_scale_factor(1.0);
        let mut tree = Tree::default();
        tree.add_root(id(0))
            .unwrap_or_else(|error| unreachable!("test root: {error}"));
        Surface::new(
            tree,
            id(0),
            crate::Options::default().background,
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, fixture.ops()?)?;
    events.borrow_mut().clear();
    test(cx, &entity, &events)
}

fn commit(cx: &mut VisualTestContext, entity: &Entity<Surface>, ops: Vec<Op>) -> TestResult {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                Batch {
                    version: tansy_core::PROTOCOL_VERSION,
                    ops,
                },
                cx,
            )
        })
    })?;
    Ok(())
}

fn act(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
    target: ActionTarget,
    action: AccessibilityAction,
) {
    let weak = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(&weak, target, action, window, cx);
    });
}

fn update(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> accesskit::TreeUpdate {
    cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface.renderer.accessibility_update(
            &surface.tree,
            Bounds::default(),
            window.scale_factor(),
        )
    })
}

fn consumer(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> accesskit_consumer::Tree {
    accesskit_consumer::Tree::new(update(cx, entity), true)
}

fn node(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), accesskit::TreeId::ROOT)
        .unwrap_or_else(|| unreachable!("node {node} is published"))
}

fn placeholder(row: u32) -> u64 {
    ActionTarget::placeholder(id(LIST), row).get()
}

/// What one published row says about its outline structure.
#[derive(Debug, PartialEq)]
struct Published {
    id: u64,
    role: Role,
    level: Option<usize>,
    expanded: Option<bool>,
    /// Expand and Collapse, which are always advertised together.
    discloses: bool,
}

fn published(consumer: &accesskit_consumer::Tree) -> Vec<Published> {
    node(consumer, LIST)
        .children()
        .map(|row| {
            let data = row.data();
            let expand = data.supports_action(Action::Expand);
            assert_eq!(expand, data.supports_action(Action::Collapse));
            Published {
                id: row.locate().0.0,
                role: row.role(),
                level: data.level(),
                expanded: data.is_expanded(),
                discloses: expand,
            }
        })
        .collect()
}

fn row(id: u64, role: Role, level: Option<usize>, expanded: Option<bool>) -> Published {
    Published {
        id,
        role,
        level,
        expanded,
        discloses: expanded.is_some(),
    }
}

fn intents(events: &Events) -> Vec<(NodeId, Disclosure)> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Disclosure(intent) => Some((event.node, intent)),
            _ => None,
        })
        .collect()
}

fn intent(index: u32, revision: u64, action: DisclosureAction) -> (NodeId, Disclosure) {
    let intent = Disclosure::new(
        revision,
        index,
        action,
        false,
        DisclosureInput::Accessibility,
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    (id(LIST), intent)
}

fn patch_row(row: u64, props: PropsPatch) -> Op {
    Op::Patch { id: id(row), props }
}

fn outline_patch(value: OutlineRow) -> PropsPatch {
    PropsPatch {
        view: tansy_core::ViewPatch {
            outline_row: Patch::Set(value),
            ..tansy_core::ViewPatch::default()
        }
        .into(),
        ..PropsPatch::default()
    }
}

#[::core::prelude::v1::test]
fn outline_lists_publish_a_tree_of_tree_items() -> TestResult {
    for fixture in [WINDOWED, PLAIN] {
        with_list(fixture, |cx, entity, _| {
            let consumer = consumer(cx, entity);
            let list = node(&consumer, LIST);
            assert_eq!(list.role(), Role::Tree);
            // LS-6's selection semantics are unchanged on the Tree.
            assert!(list.is_multiselectable());
            for item in list.children() {
                assert_eq!(item.role(), Role::TreeItem);
                assert_eq!(item.is_selected(), Some(false));
                assert!(item.data().supports_action(Action::Click));
            }
            // The adapter answers AXRows and AXSelectedRows from these items.
            assert_eq!(list.items(accesskit_consumer::common_filter).count(), 6);
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn mounted_rows_publish_level_and_only_branches_publish_expansion() -> TestResult {
    with_list(WINDOWED, |cx, entity, _| {
        let consumer = consumer(cx, entity);
        assert_eq!(
            published(&consumer),
            [
                row(BRANCH_OPEN, Role::TreeItem, Some(1), Some(true)),
                row(BRANCH_SHUT, Role::TreeItem, Some(2), Some(false)),
                // A leaf's expansion is absent, even over a declared `expanded`.
                row(LEAF, Role::TreeItem, Some(3), None),
                // Undeclared structure is unknown, as is a placeholder's.
                row(UNDECLARED, Role::TreeItem, None, None),
                row(placeholder(4), Role::TreeItem, None, None),
                row(placeholder(5), Role::TreeItem, None, None),
            ]
        );
        assert!(node(&consumer, placeholder(4)).is_busy());
        // Names stay the declared label; no structure is spoken through the label.
        assert_eq!(
            node(&consumer, BRANCH_SHUT).label().as_deref(),
            Some("Beta")
        );
        assert_eq!(node(&consumer, LEAF).label().as_deref(), Some("Gamma"));
        Ok(())
    })?;
    // A plain list's neighbour row 5 publishes without layout, from the same cache.
    with_list(PLAIN, |cx, entity, _| {
        let consumer = consumer(cx, entity);
        let rows = published(&consumer);
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows.last(),
            Some(&row(FIRST + 5, Role::TreeItem, Some(2), None))
        );
        assert_eq!(
            rows.first(),
            Some(&row(BRANCH_OPEN, Role::TreeItem, Some(1), Some(true)))
        );
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn non_outline_lists_are_unchanged() -> TestResult {
    for windowed in [true, false] {
        let fixture = Fixture {
            outline: false,
            windowed,
            count: if windowed { 1_000 } else { 40 },
        };
        with_list(fixture, |cx, entity, _| {
            let consumer = consumer(cx, entity);
            assert_eq!(node(&consumer, LIST).role(), Role::ListBox);
            for published in published(&consumer) {
                assert_eq!(published.role, Role::ListItem);
                assert_eq!(published.level, None);
                assert!(!published.discloses);
            }
            // The fixture's declared `expanded` survives on a row native does not own.
            assert_eq!(node(&consumer, LEAF).data().is_expanded(), Some(true));
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn publication_stays_bounded_by_the_list_window() -> TestResult {
    let mut counts = Vec::new();
    for outline in [false, true] {
        let fixture = Fixture {
            outline,
            windowed: true,
            count: 1_000_000,
        };
        with_list(fixture, |cx, entity, _| {
            counts.push(update(cx, entity).nodes.len());
            Ok(())
        })?;
    }
    assert_eq!(counts.first(), counts.last());
    assert!(
        counts.first().is_some_and(|&count| count < 16),
        "{counts:?}"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn the_focused_outline_publishes_its_cursor_tree_item_as_active_descendant() -> TestResult {
    with_list(WINDOWED, |cx, entity, _| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                surface
                    .renderer
                    .change_focus(&surface.tree, Some(id(LIST)), true);
            });
        });
        commit(
            cx,
            entity,
            vec![Op::SetListSelection(Box::new(ListSelectionRequest::new(
                id(LIST),
                0,
                vec![SelectionRange { start: 1, count: 1 }].into(),
                Some(1),
                Some(1),
            )?))],
        )?;
        let consumer = consumer(cx, entity);
        let focus = consumer.state().focus();
        assert_eq!(
            focus.as_ref().map(|node| node.locate().0.0),
            Some(BRANCH_SHUT)
        );
        assert_eq!(focus.map(|node| node.role()), Some(Role::TreeItem));
        assert_eq!(node(&consumer, BRANCH_SHUT).is_selected(), Some(true));
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn expand_and_collapse_post_ordered_accessibility_intents() -> TestResult {
    assert_eq!(
        AccessibilityAction::request(Action::Expand, None),
        Some(AccessibilityAction::Expand)
    );
    assert_eq!(
        AccessibilityAction::request(Action::Collapse, None),
        Some(AccessibilityAction::Collapse)
    );
    for fixture in [WINDOWED, PLAIN] {
        with_list(fixture, |cx, entity, events| {
            act(
                cx,
                entity,
                ActionTarget::Node(id(BRANCH_SHUT)),
                AccessibilityAction::Expand,
            );
            act(
                cx,
                entity,
                ActionTarget::Node(id(BRANCH_OPEN)),
                AccessibilityAction::Collapse,
            );
            // The intent names a desired state, so it is posted whatever the row
            // currently declares.
            act(
                cx,
                entity,
                ActionTarget::Node(id(BRANCH_OPEN)),
                AccessibilityAction::Expand,
            );
            assert_eq!(
                intents(events),
                [
                    intent(1, 1, DisclosureAction::Expand),
                    intent(0, 1, DisclosureAction::Collapse),
                    intent(0, 1, DisclosureAction::Expand),
                ]
            );
            // Nothing else is posted: no focus, selection or press.
            assert_eq!(events.borrow().len(), 3);
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn intents_name_the_current_row_space() -> TestResult {
    with_list(WINDOWED, |cx, entity, events| {
        // Two rows are inserted above the mounted window: the branch moves to row 3.
        commit(
            cx,
            entity,
            vec![Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                2,
                1_002,
                vec![ListRun { start: 2, count: 4 }].into(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 2,
                }]
                .into(),
            )?))],
        )?;
        events.borrow_mut().clear();
        act(
            cx,
            entity,
            ActionTarget::Node(id(BRANCH_SHUT)),
            AccessibilityAction::Expand,
        );
        assert_eq!(intents(events), [intent(3, 2, DisclosureAction::Expand)]);
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn leaves_placeholders_and_hidden_targets_take_no_disclosure() -> TestResult {
    with_list(WINDOWED, |cx, entity, events| {
        for target in [
            ActionTarget::Node(id(LEAF)),
            ActionTarget::Node(id(UNDECLARED)),
            ActionTarget::placeholder(id(LIST), 4),
            // The list itself is not a row.
            ActionTarget::Node(id(LIST)),
        ] {
            for action in [AccessibilityAction::Expand, AccessibilityAction::Collapse] {
                act(cx, entity, target, action);
            }
        }
        assert!(events.borrow().is_empty());
        // A display-hidden branch, then an accessibility-hidden one.
        commit(
            cx,
            entity,
            vec![patch_row(
                BRANCH_OPEN,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            )],
        )?;
        act(
            cx,
            entity,
            ActionTarget::Node(id(BRANCH_OPEN)),
            AccessibilityAction::Collapse,
        );
        commit(
            cx,
            entity,
            vec![patch_row(
                BRANCH_SHUT,
                PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(Accessibility {
                        hidden: true,
                        ..Accessibility::default()
                    }))),
                    ..PropsPatch::default()
                },
            )],
        )?;
        act(
            cx,
            entity,
            ActionTarget::Node(id(BRANCH_SHUT)),
            AccessibilityAction::Expand,
        );
        assert!(intents(events).is_empty());
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn destroyed_and_redeclared_branches_take_no_disclosure() -> TestResult {
    // A destroyed branch, whose request was queued before its commit.
    with_list(WINDOWED, |cx, entity, events| {
        commit(
            cx,
            entity,
            vec![
                Op::Remove {
                    parent: id(LIST),
                    child: id(BRANCH_SHUT),
                },
                Op::Destroy {
                    id: id(BRANCH_SHUT),
                },
                Op::ListRows(Box::new(ListRowsRequest::new(
                    id(LIST),
                    2,
                    999,
                    vec![ListRun { start: 0, count: 3 }].into(),
                    vec![ListSplice {
                        at: 1,
                        remove: 1,
                        insert: 0,
                    }]
                    .into(),
                )?)),
            ],
        )?;
        events.borrow_mut().clear();
        act(
            cx,
            entity,
            ActionTarget::Node(id(BRANCH_SHUT)),
            AccessibilityAction::Expand,
        );
        assert!(intents(events).is_empty());
        // A branch redeclared as a leaf stops taking disclosure at once.
        commit(
            cx,
            entity,
            vec![patch_row(
                BRANCH_OPEN,
                outline_patch(OutlineRow::new(1, false, false)?),
            )],
        )?;
        act(
            cx,
            entity,
            ActionTarget::Node(id(BRANCH_OPEN)),
            AccessibilityAction::Collapse,
        );
        assert!(intents(events).is_empty());
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn only_branches_listen_for_expand_and_collapse() -> TestResult {
    with_list(WINDOWED, |cx, entity, _| {
        let targets = cx.update(|_, cx| {
            let surface = entity.read(cx);
            Snapshot::build(&surface.tree, &surface.renderer, Bounds::default(), 1.0)
                .publish(|target| accesskit::NodeId(target.get()))
                .targets
        });
        let disclosing: Vec<_> = targets
            .iter()
            .flat_map(|target| target.listeners())
            .filter(|&(_, action, _)| matches!(action, Action::Expand | Action::Collapse))
            .map(|(_, action, target)| (action, target))
            .collect();
        assert_eq!(
            disclosing,
            [
                (Action::Expand, ActionTarget::Node(id(BRANCH_OPEN))),
                (Action::Collapse, ActionTarget::Node(id(BRANCH_OPEN))),
                (Action::Expand, ActionTarget::Node(id(BRANCH_SHUT))),
                (Action::Collapse, ActionTarget::Node(id(BRANCH_SHUT))),
            ]
        );
        Ok(())
    })
}

/// Counts what the consumer reports changed between two snapshots.
#[derive(Default)]
struct Changes {
    added: Vec<u64>,
    updated: Vec<u64>,
    removed: Vec<u64>,
}

impl accesskit_consumer::TreeChangeHandler for Changes {
    fn node_added(&mut self, node: &accesskit_consumer::Node<'_>) {
        self.added.push(node.locate().0.0);
    }

    fn node_updated(
        &mut self,
        _old: &accesskit_consumer::Node<'_>,
        new: &accesskit_consumer::Node<'_>,
    ) {
        self.updated.push(new.locate().0.0);
    }

    fn focus_moved(
        &mut self,
        _old: Option<&accesskit_consumer::Node<'_>>,
        _new: Option<&accesskit_consumer::Node<'_>>,
    ) {
    }

    fn node_removed(&mut self, node: &accesskit_consumer::Node<'_>) {
        self.removed.push(node.locate().0.0);
    }
}

#[::core::prelude::v1::test]
fn a_declaration_change_updates_only_that_rows_node() -> TestResult {
    with_list(WINDOWED, |cx, entity, _| {
        let mut consumer = consumer(cx, entity);
        let patch = patch_row(BRANCH_SHUT, outline_patch(OutlineRow::new(2, true, true)?));
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| -> TestResult {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops: vec![patch],
                    },
                    cx,
                )?;
                // The existing invalidation: one live change marks the snapshot dirty.
                assert!(surface.renderer.a11y_dirty);
                Ok(())
            })
        })?;
        let mut changes = Changes::default();
        consumer.update_and_process_changes(update(cx, entity), &mut changes);
        assert!(changes.added.is_empty() && changes.removed.is_empty());
        assert_eq!(changes.updated, [BRANCH_SHUT]);
        assert_eq!(
            node(&consumer, BRANCH_SHUT).data().is_expanded(),
            Some(true)
        );
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn million_row_outline_keeps_working_while_the_event_consumer_is_stalled() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    native.handle().submit(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: Fixture {
            outline: true,
            windowed: true,
            count: 1_000_000,
        }
        .ops()?,
    })?;
    native.apply_next()?;
    native.render_pass();
    native.focus_steps(1, false);
    native.take_events();
    // Match the windowed stalled-fling harness: no consumer drains events or
    // answers range requests until all native input and render passes finish.
    for name in ["down", "right", "down", "right", "left"] {
        native.key(name, tansy_core::Modifiers::default(), true, false);
    }
    native.scroll_at((50.0, 50.0), 0.0, -10_000.0);
    native.render_pass();
    assert!(native.scroll_offset(id(LIST)).ok_or("scroll offset")?.y > 0.0);
    assert!(
        native.painted_bounds(id(FIRST)).is_none(),
        "unmounted viewport must not paint old rows"
    );
    let events = native.take_events();
    let disclosures: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Disclosure(intent) => Some(intent),
            _ => None,
        })
        .collect();
    assert_eq!(disclosures.len(), 3);
    assert_eq!(
        disclosures
            .iter()
            .map(|intent| (intent.index(), intent.action))
            .collect::<Vec<_>>(),
        vec![
            (0, DisclosureAction::Right),
            (1, DisclosureAction::Right),
            (1, DisclosureAction::Left)
        ]
    );
    assert!(disclosures.iter().all(|intent| intent.rows_revision() == 1));
    assert!(events.iter().any(|event| matches!(&event.kind,
        EventKind::SelectionChange(snapshot) if snapshot.cursor == Some(1))));
    assert!(events.iter().any(|event| matches!(&event.kind,
        EventKind::ListRange(range) if range.start() > 4)));
    // Native reveal must also work without a mounted target or a JS reply.
    native.timed_placeholder_reveal(id(LIST), 700_000);
    assert!(native.scroll_offset(id(LIST)).ok_or("revealed offset")?.y > 1_000_000.0);
    native.render_pass();
    Ok(())
}

/// A list of 20-point rows with a branch at row `branch()` whose collapse removes the
/// `removed()` rows below it: a 1,000,000-row windowed list mounting rows 500,000 to
/// 500,003 (nodes `FIRST` on), or 1,000 mounted rows (node `FIRST + row`).
#[derive(Clone, Copy)]
struct Collapse {
    outline: bool,
    windowed: bool,
}

impl Collapse {
    fn branch(self) -> u32 {
        if self.windowed { 500_000 } else { 500 }
    }

    fn removed(self) -> u32 {
        if self.windowed { 100_000 } else { 100 }
    }

    fn count(self) -> u32 {
        if self.windowed { 1_000_000 } else { 1_000 }
    }

    /// The node of a mounted row.
    fn node(self, row: u32) -> NodeId {
        let first_mounted = if self.windowed { self.branch() } else { 0 };
        id(FIRST + u64::from(row - first_mounted))
    }

    fn start(row: u32) -> f32 {
        f32::from(u16::try_from(row / 1000).unwrap_or_else(|_| unreachable!("fixture row")))
            * 20_000.0
            + f32::from(u16::try_from(row % 1000).unwrap_or_else(|_| unreachable!("fixture row")))
                * 20.0
    }

    fn mount(self) -> Result<crate::headless::Headless, Box<dyn Error>> {
        let mut native = crate::headless::Headless::new()?;
        let mut ops = Fixture {
            outline: self.outline,
            windowed: self.windowed,
            count: self.count(),
        }
        .ops()?;
        if self.windowed {
            ops.retain(|op| !matches!(op, Op::ListRows(_)));
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                1,
                self.count(),
                vec![ListRun {
                    start: self.branch(),
                    count: 4,
                }]
                .into(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: self.count(),
                }]
                .into(),
            )?)));
        }
        native.handle().submit(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        })?;
        native.apply_next()?;
        native.render_pass();
        Ok(native)
    }

    /// Collapses the branch: the rows below it leave the list in one commit.
    fn collapse(self, native: &mut crate::headless::Headless) -> TestResult {
        let mut ops = Vec::new();
        if self.outline {
            ops.push(Op::Patch {
                id: self.node(self.branch()),
                props: outline_patch(OutlineRow::new(1, true, false)?),
            });
        }
        let mounted_below = if self.windowed { 3 } else { self.removed() };
        for row in self.branch() + 1..=self.branch() + mounted_below {
            ops.extend([
                Op::Remove {
                    parent: id(LIST),
                    child: self.node(row),
                },
                Op::Destroy { id: self.node(row) },
            ]);
        }
        let count = self.count() - self.removed();
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            2,
            count,
            vec![if self.windowed {
                ListRun {
                    start: self.branch(),
                    count: 1,
                }
            } else {
                ListRun { start: 0, count }
            }]
            .into(),
            vec![ListSplice {
                at: self.branch() + 1,
                remove: self.removed(),
                insert: 0,
            }]
            .into(),
        )?)));
        native.handle().submit(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        })?;
        native.apply_next()?;
        native.render_pass();
        Ok(())
    }

    /// Scrolls 40 points past the branch, so the anchor is the second row below it
    /// and the branch is above the viewport; collapses it; returns the new offset.
    fn collapse_below_the_branch(self) -> Result<f32, Box<dyn Error>> {
        let mut native = self.mount()?;
        native.scroll_at((50.0, 50.0), 0.0, -(Self::start(self.branch()) + 40.0));
        assert!(
            native
                .painted_bounds(self.node(self.branch() + 2))
                .is_some()
        );
        assert!(native.painted_bounds(self.node(self.branch())).is_none());
        self.collapse(&mut native)?;
        let offset = native.scroll_offset(id(LIST)).ok_or("offset")?.y;
        if self.outline {
            let list = native.painted_bounds(id(LIST)).ok_or("list")?;
            let branch = native
                .painted_bounds(self.node(self.branch()))
                .ok_or("collapsed branch in view")?;
            assert!((branch.y - list.y).abs() < 1.0, "{branch:?} in {list:?}");
        }
        Ok(offset)
    }
}

#[::core::prelude::v1::test]
fn collapsing_a_large_subtree_preserves_a_surviving_keyed_scroll_anchor() -> TestResult {
    let collapse = Collapse {
        outline: true,
        windowed: true,
    };
    let mut native = collapse.mount()?;
    native.scroll_at((50.0, 50.0), 0.0, -10_000_000.0);
    let before = native.painted_bounds(id(FIRST)).ok_or("branch anchor")?;
    collapse.collapse(&mut native)?;
    assert!((native.scroll_offset(id(LIST)).ok_or("offset")?.y - 10_000_000.0).abs() < 1.0);
    assert!(
        (native
            .painted_bounds(id(FIRST))
            .ok_or("surviving branch")?
            .y
            - before.y)
            .abs()
            < 1.0
    );
    Ok(())
}

// The anchor (row 500,002) is removed with the branch's subtree. The branch, 40
// points above the viewport, is pinned to its leading edge, rather than the next
// survivor (old row 600,001) keeping its screen start 2,000,000 points down.
#[::core::prelude::v1::test]
fn collapsing_a_large_subtree_falls_back_to_the_branch_when_the_anchor_is_removed() -> TestResult {
    let offset = Collapse {
        outline: true,
        windowed: true,
    }
    .collapse_below_the_branch()?;
    assert!((offset - 10_000_000.0).abs() < 1.0, "{offset}");
    Ok(())
}

// The same collapse in a list of mounted rows, which correspond by identity.
#[::core::prelude::v1::test]
fn collapsing_a_mounted_subtree_falls_back_to_the_branch_when_the_anchor_is_removed() -> TestResult
{
    let offset = Collapse {
        outline: true,
        windowed: false,
    }
    .collapse_below_the_branch()?;
    assert!((offset - 10_000.0).abs() < 1.0, "{offset}");
    Ok(())
}

// A list that declares no outline keeps the next survivor at its old screen start:
// old row 600,001 (or 601) was 2,000,000 (or 1,980) points down.
#[::core::prelude::v1::test]
fn a_plain_list_with_the_same_splice_keeps_the_next_survivor_still() -> TestResult {
    let windowed = Collapse {
        outline: false,
        windowed: true,
    }
    .collapse_below_the_branch()?;
    assert!((windowed - 8_000_040.0).abs() < 1.0, "{windowed}");
    let mounted = Collapse {
        outline: false,
        windowed: false,
    }
    .collapse_below_the_branch()?;
    assert!((mounted - 8_040.0).abs() < 1.0, "{mounted}");
    Ok(())
}
