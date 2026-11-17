//! Combobox accessibility (CB-5): the linked input publishes `EditableComboBox` with
//! `has_popup`, `expanded` and, while its popup is shown, `controls`; the passive popup
//! is an ordinary View holding a `ListBox` whose rows publish `selected`; the consumer's
//! focus stays on the input while the native cursor moves; and native changes refresh
//! the cached snapshot with no JS responder. Every event goes to a recording sink that
//! never commits back, so each test runs as if JS were blocked.
use super::{COMBOBOX_INPUTS, SharedSnapshot, Snapshot, actions::ActionTarget};
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
    accesskit::{self, Action, HasPopup, Role},
    point, px,
};
use std::{cell::RefCell, error::Error, rc::Rc};
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityText, Batch, Combobox, Event, EventKind,
    ItemExtent, Kind, Layer, Length, ListAxis, ListConfig, ListExtent, ListMetadata,
    ListRowsRequest, ListRun, ListSplice, NodeId, NonNegative, Op, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props, SelectionConfig,
    SelectionHighlight, SelectionMode, Style, TextInputProps, Tree,
};

type TestResult = Result<(), Box<dyn Error>>;

// Creation order: core requires every new ID to exceed the last one.
const INPUT: u64 = 65_536;
const BUTTON: u64 = 65_537;
const PLAIN: u64 = 65_538;
const POPOVER: u64 = 65_539;
const LIST: u64 = 65_540;
const FIRST: u64 = 65_541;
const ROWS: u64 = 3;
/// The host Group every page-level node is published under in a test snapshot.
const HOST: u64 = 1;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
}

fn sized(width: f64, height: f64) -> Result<Style, Box<dyn Error>> {
    Ok(Style {
        width: Some(Length::Points(NonNegative::new(width)?)),
        height: Some(Length::Points(NonNegative::new(height)?)),
        ..Style::default()
    })
}

fn labelled(label: &str) -> Result<Accessibility, Box<dyn Error>> {
    Ok(Accessibility {
        label: AccessibilityText::new(label.into())?,
        ..Accessibility::default()
    })
}

/// A combobox input with value "ap", its chevron button, a plain input with the same
/// value and placeholder for parity, and an open passive popover anchored to the
/// combobox input holding a three-row single-selection list.
#[derive(Default)]
struct Fixture {
    /// The combobox input's declared role.
    role: Option<AccessibilityRole>,
    /// The popover's declared label; unlabelled, it publishes nothing of its own.
    popover_label: Option<&'static str>,
    /// The list is accessibility-hidden, so it is shown but never published.
    list_hidden: bool,
    /// The input declares no `combobox` link.
    unlinked: bool,
}

impl Fixture {
    fn input(&self, combobox: bool) -> Result<Kind, Box<dyn Error>> {
        let mut input = TextInputProps {
            combobox: (combobox && !self.unlinked).then(|| {
                Box::new(Combobox {
                    list: Some(id(LIST)),
                    button: Some(id(BUTTON)),
                })
            }),
            value: Some("ap".into()),
            placeholder: "Fruit".into(),
            ..TextInputProps::default()
        };
        *input.props.style = sized(200.0, 30.0)?;
        if combobox {
            input.props.accessibility = Some(Box::new(Accessibility {
                role: self.role,
                ..Accessibility::default()
            }));
        }
        Ok(Kind::TextInput(Box::new(input)))
    }

    fn ops(&self) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut ops = vec![
            Op::Create {
                id: id(INPUT),
                kind: self.input(true)?,
            },
            Op::Create {
                id: id(BUTTON),
                kind: Kind::View(Props {
                    press: true,
                    focusable: true,
                    style: sized(40.0, 30.0)?.into(),
                    accessibility: Some(Box::new(labelled("Show suggestions")?)),
                    ..Props::default()
                }),
            },
            Op::Create {
                id: id(PLAIN),
                kind: self.input(false)?,
            },
            Op::Create {
                id: id(POPOVER),
                kind: Kind::View(Props {
                    view: Layer::Popover(PopoverLayer {
                        anchor: PopoverAnchor::Node(id(INPUT)),
                        side: PopoverSide::Bottom,
                        align: PopoverAlign::Start,
                        offset: NonNegative::ZERO,
                        match_width: false,
                        navigation: PopoverNavigation::None,
                        initial_focus: PopoverInitialFocus::First,
                    })
                    .into(),
                    style: sized(200.0, 60.0)?.into(),
                    accessibility: self.popover_label.map(labelled).transpose()?.map(Box::new),
                    ..Props::default()
                }),
            },
            Op::Create {
                id: id(LIST),
                kind: Kind::View(Props {
                    style: sized(200.0, 60.0)?.into(),
                    list: Some(Box::new(ListConfig {
                        axis: ListAxis::Vertical,
                        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                        windowed: false,
                        outline: false,
                        reorder: false,
                        overscan: None,
                        row_metadata: ListMetadata::default(),
                        selection: Some(SelectionConfig {
                            mode: SelectionMode::Single,
                            allow_empty: true,
                            highlight: SelectionHighlight::Native,
                        }),
                    })),
                    accessibility: self.list_hidden.then(|| {
                        Box::new(Accessibility {
                            hidden: true,
                            ..Accessibility::default()
                        })
                    }),
                    ..Props::default()
                }),
            },
        ];
        for (parent, child) in [(0, INPUT), (0, BUTTON), (0, PLAIN), (0, POPOVER)] {
            ops.push(append(parent, child));
        }
        ops.push(append(POPOVER, LIST));
        for (row, label) in (FIRST..FIRST + ROWS).zip(["Apple", "Apricot", "Avocado"]) {
            ops.extend([
                Op::Create {
                    id: id(row),
                    kind: Kind::View(Props {
                        accessibility: Some(Box::new(labelled(label)?)),
                        ..Props::default()
                    }),
                },
                append(LIST, row),
            ]);
        }
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            3,
            vec![ListRun { start: 0, count: 3 }].into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 3,
            }]
            .into(),
        )?)));
        Ok(ops)
    }
}

fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

type Events = Rc<RefCell<Vec<Event>>>;

fn with_combobox(
    fixture: &Fixture,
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

/// The surface bounds popover layers are placed in, as paint places them.
fn viewport(cx: &mut VisualTestContext) -> Bounds<gpui::Pixels> {
    cx.update(|window, _| Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()))
}

fn consumer(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> accesskit_consumer::Tree {
    let viewport = viewport(cx);
    let update = cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface
            .renderer
            .accessibility_update(&surface.tree, viewport, window.scale_factor())
    });
    accesskit_consumer::Tree::new(update, true)
}

fn published(
    consumer: &accesskit_consumer::Tree,
    node: u64,
) -> Option<accesskit_consumer::Node<'_>> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), accesskit::TreeId::ROOT)
}

fn node(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    published(consumer, node).unwrap_or_else(|| unreachable!("node {node} is published"))
}

/// The tree-local ids a published node's `controls` name.
fn controls(consumer: &accesskit_consumer::Tree, node: u64) -> Vec<u64> {
    published(consumer, node).map_or_else(Vec::new, |node| {
        node.controls()
            .map(|control| control.locate().0.0)
            .collect()
    })
}

/// Each published row's `selected`, in row order.
fn selected(consumer: &accesskit_consumer::Tree) -> Vec<Option<bool>> {
    (FIRST..FIRST + ROWS)
        .map(|row| node(consumer, row).is_selected())
        .collect()
}

fn consumer_focus(consumer: &accesskit_consumer::Tree) -> Option<u64> {
    consumer.state().focus().map(|node| node.locate().0.0)
}

fn focus_target(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> Option<NodeId> {
    cx.update(|_, cx| entity.read(cx).renderer.focus_target())
}

/// Tab from no focus reaches the combobox input, the first focusable node.
fn focus_input(cx: &mut VisualTestContext, entity: &Entity<Surface>) {
    cx.simulate_keystrokes("tab");
    assert_eq!(focus_target(cx, entity), Some(id(INPUT)));
}

#[derive(Clone, Copy, Debug)]
enum Dismissal {
    Escape,
    OutsidePress,
    Removal,
}

fn dismiss(cx: &mut VisualTestContext, entity: &Entity<Surface>, how: Dismissal) -> TestResult {
    match how {
        Dismissal::Escape => cx.simulate_keystrokes("escape"),
        Dismissal::OutsidePress => {
            let corner = viewport(cx).bottom_right() - point(px(5.0), px(5.0));
            cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(corner, MouseButton::Left, Modifiers::default());
        }
        Dismissal::Removal => commit(
            cx,
            entity,
            vec![
                Op::Remove {
                    parent: id(0),
                    child: id(POPOVER),
                },
                Op::Destroy { id: id(POPOVER) },
            ],
        )?,
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_linked_input_is_an_editable_combobox_text_input_unless_it_declares_a_role() -> TestResult {
    with_combobox(&Fixture::default(), |cx, entity, _| {
        let tree = consumer(cx, entity);
        let input = node(&tree, INPUT);
        let plain = node(&tree, PLAIN);
        assert_eq!(input.role(), Role::EditableComboBox);
        assert_eq!(plain.role(), Role::TextInput);
        // Still a text input: the live value, placeholder, text-range support and
        // actions are exactly a plain input's.
        assert!(input.is_text_input());
        assert_eq!(input.value().as_deref(), Some("ap"));
        assert_eq!(input.value(), plain.value());
        assert_eq!(input.placeholder(), plain.placeholder());
        assert_eq!(input.supports_text_ranges(), plain.supports_text_ranges());
        for action in [Action::Click, Action::Focus, Action::SetValue] {
            assert_eq!(
                input.data().supports_action(action),
                plain.data().supports_action(action),
                "{action:?}"
            );
        }
        assert_eq!(input.has_popup(), Some(HasPopup::Listbox));
        assert!(input.supports_expand_collapse());
        assert_eq!(plain.has_popup(), None);
        assert_eq!(plain.data().is_expanded(), None);
        // Typing reaches the published value.
        focus_input(cx, entity);
        cx.simulate_input("p");
        assert_eq!(
            node(&consumer(cx, entity), INPUT).value().as_deref(),
            Some("app")
        );
        Ok(())
    })?;
    let declared = Fixture {
        role: Some(AccessibilityRole::SearchBox),
        ..Fixture::default()
    };
    with_combobox(&declared, |cx, entity, _| {
        let tree = consumer(cx, entity);
        let input = node(&tree, INPUT);
        assert_eq!(input.role(), Role::SearchInput);
        // The popup state follows the link, not the role.
        assert_eq!(input.has_popup(), Some(HasPopup::Listbox));
        assert_eq!(input.data().is_expanded(), Some(false));
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn expanded_and_controls_follow_the_shown_popup_and_a_dismissed_popup_publishes_nothing()
-> TestResult {
    for how in [
        Dismissal::Escape,
        Dismissal::OutsidePress,
        Dismissal::Removal,
    ] {
        with_combobox(&Fixture::default(), |cx, entity, events| {
            // Unfocused, the link is not resolved: the popup is drawn and published,
            // but it is not this input's shown popup.
            let tree = consumer(cx, entity);
            assert_eq!(node(&tree, INPUT).data().is_expanded(), Some(false));
            assert!(controls(&tree, INPUT).is_empty());
            assert!(published(&tree, LIST).is_some());
            focus_input(cx, entity);
            let tree = consumer(cx, entity);
            let input = node(&tree, INPUT);
            assert_eq!(input.data().is_expanded(), Some(true), "{how:?}");
            assert_eq!(controls(&tree, INPUT), vec![LIST]);
            assert_eq!(
                input.controls().map(|list| list.role()).collect::<Vec<_>>(),
                vec![Role::ListBox]
            );
            events.borrow_mut().clear();
            dismiss(cx, entity, how)?;
            let tree = consumer(cx, entity);
            assert_eq!(
                node(&tree, INPUT).data().is_expanded(),
                Some(false),
                "{how:?}"
            );
            assert!(controls(&tree, INPUT).is_empty(), "{how:?}");
            for gone in [POPOVER, LIST, FIRST] {
                assert!(published(&tree, gone).is_none(), "{how:?} {gone}");
            }
            // The page stays published.
            assert!(published(&tree, PLAIN).is_some());
            assert!(published(&tree, BUTTON).is_some());
            if !matches!(how, Dismissal::Removal) {
                // Native dismissal asked JS to close; nothing answered.
                assert!(
                    events
                        .borrow()
                        .iter()
                        .any(|event| event.kind == EventKind::RequestClose)
                );
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn controls_name_only_a_published_list_through_the_host_map_on_fresh_and_cached_frames()
-> TestResult {
    for list_hidden in [false, true] {
        let fixture = Fixture {
            list_hidden,
            ..Fixture::default()
        };
        with_combobox(&fixture, |cx, entity, _| {
            focus_input(cx, entity);
            let viewport = viewport(cx);
            // The host's map is a hash; any non-identity map shows the relation is
            // resolved through it rather than written as a Tansy id.
            let map = |target: ActionTarget| accesskit::NodeId(target.get() ^ 0x5A5A_0000);
            let (cached, fresh) = cx.update(|window, cx| {
                let surface = entity.read(cx);
                let snapshot = Snapshot::build(
                    &surface.tree,
                    &surface.renderer,
                    viewport,
                    window.scale_factor(),
                );
                (snapshot.publish_cached(map), snapshot.publish(map))
            });
            for publication in [cached, fresh] {
                let controlled: Vec<_> = publication
                    .nodes
                    .iter()
                    .filter(|(_, node)| !node.controls().is_empty())
                    .map(|(id, node)| (*id, node.controls().to_vec()))
                    .collect();
                let expected = if list_hidden {
                    Vec::new()
                } else {
                    vec![(
                        map(ActionTarget::Node(id(INPUT))),
                        vec![map(ActionTarget::Node(id(LIST)))],
                    )]
                };
                assert_eq!(controlled, expected, "list hidden: {list_hidden}");
            }
            // A shown but unpublished list leaves the input expanded with no relation,
            // which the consumer would otherwise unwrap into a panic.
            let tree = consumer(cx, entity);
            assert_eq!(node(&tree, INPUT).data().is_expanded(), Some(true));
            assert_eq!(published(&tree, LIST).is_some(), !list_hidden);
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn the_passive_popup_is_an_ordinary_view_and_the_button_sits_beside_the_input() -> TestResult {
    for label in [None, Some("Suggestions")] {
        let fixture = Fixture {
            popover_label: label,
            ..Fixture::default()
        };
        with_combobox(&fixture, |cx, entity, _| {
            focus_input(cx, entity);
            let tree = consumer(cx, entity);
            let list = node(&tree, LIST);
            assert_eq!(list.role(), Role::ListBox);
            if let Some(label) = label {
                // A labelled View is a Group, never a dialog or menu.
                let popover = node(&tree, POPOVER);
                assert_eq!(popover.role(), Role::Group);
                assert!(!popover.data().is_modal());
                assert_eq!(popover.label().as_deref(), Some(label));
                assert_eq!(list.parent_id(), Some(popover.id()));
            } else {
                // An unlabelled View is transparent: the list joins the page.
                assert!(published(&tree, POPOVER).is_none());
                assert_eq!(list.parent().map(|parent| parent.locate().0.0), Some(HOST));
            }
            // Nothing blocks: the page stays published beside the popup.
            for page in [INPUT, BUTTON, PLAIN] {
                assert!(published(&tree, page).is_some(), "{page}");
            }
            let button = node(&tree, BUTTON);
            assert_eq!(button.role(), Role::Button);
            assert_eq!(button.label().as_deref(), Some("Show suggestions"));
            assert_eq!(button.parent_id(), node(&tree, INPUT).parent_id());
            assert_eq!(node(&tree, INPUT).children().count(), 0);
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn focus_stays_on_the_input_while_arrowing_and_rows_publish_the_native_selection() -> TestResult {
    with_combobox(&Fixture::default(), |cx, entity, events| {
        focus_input(cx, entity);
        let tree = consumer(cx, entity);
        assert_eq!(consumer_focus(&tree), Some(INPUT));
        assert_eq!(selected(&tree), vec![Some(false); 3]);
        for (key, expected) in [
            ("down", [true, false, false]),
            ("down", [false, true, false]),
            ("up", [true, false, false]),
        ] {
            cx.simulate_keystrokes(key);
            let tree = consumer(cx, entity);
            assert_eq!(consumer_focus(&tree), Some(INPUT), "{key}");
            assert!(node(&tree, INPUT).is_focused());
            assert_eq!(selected(&tree), expected.map(Some).to_vec(), "after {key}");
            for row in FIRST..FIRST + ROWS {
                assert!(!node(&tree, row).is_focused(), "{row}");
            }
            assert_eq!(node(&tree, INPUT).data().is_expanded(), Some(true));
        }
        // The selection reached JS only as events; no reply was ever committed.
        assert!(
            events
                .borrow()
                .iter()
                .any(|event| matches!(event.kind, EventKind::SelectionChange(_)))
        );
        // Typing clears the popup cursor natively: no row is selected, the field keeps
        // the focus and the popup stays open.
        cx.simulate_input("p");
        let tree = consumer(cx, entity);
        assert_eq!(selected(&tree), vec![Some(false); 3]);
        assert_eq!(consumer_focus(&tree), Some(INPUT));
        assert_eq!(node(&tree, INPUT).data().is_expanded(), Some(true));
        assert_eq!(node(&tree, INPUT).value().as_deref(), Some("app"));
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn native_cursor_moves_clears_and_dismissals_refresh_the_cached_snapshot() -> TestResult {
    for how in [
        Dismissal::Escape,
        Dismissal::OutsidePress,
        Dismissal::Removal,
    ] {
        with_combobox(&Fixture::default(), |cx, entity, _| {
            let viewport = viewport(cx);
            let shared = SharedSnapshot::default();
            let build = |cx: &mut VisualTestContext| {
                cx.update(|window, cx| {
                    entity.update(cx, |surface, _| {
                        shared.build(
                            &surface.tree,
                            &mut surface.renderer,
                            viewport,
                            window.scale_factor(),
                        );
                        surface.renderer.counters().a11y_builds
                    })
                })
            };
            // The changed frame builds, the first quiet frame caches, later quiet
            // frames reuse; then the cache holds what the next frames publish.
            let settle = |cx: &mut VisualTestContext| {
                let before = build(cx);
                assert_eq!(build(cx), before + 1, "the first quiet frame caches");
                assert_eq!(build(cx), before + 1, "quiet frames reuse the cache");
            };
            let cached = |cx: &mut VisualTestContext, target: u64| {
                cx.update(|_, cx| {
                    entity
                        .read(cx)
                        .renderer
                        .cached_accessibility_node(ActionTarget::Node(id(target)))
                })
            };
            let cached_selected = |cx: &mut VisualTestContext| {
                (FIRST..FIRST + ROWS)
                    .map(|row| cached(cx, row).and_then(|node| node.is_selected()))
                    .collect::<Vec<_>>()
            };
            focus_input(cx, entity);
            settle(cx);
            assert_eq!(
                cached(cx, INPUT).and_then(|node| node.is_expanded()),
                Some(true)
            );
            cx.simulate_keystrokes("down");
            settle(cx);
            assert_eq!(
                cached_selected(cx),
                vec![Some(true), Some(false), Some(false)]
            );
            cx.simulate_input("p");
            settle(cx);
            assert_eq!(cached_selected(cx), vec![Some(false); 3]);
            cx.simulate_keystrokes("down");
            settle(cx);
            dismiss(cx, entity, how)?;
            settle(cx);
            assert_eq!(
                cached(cx, INPUT).and_then(|node| node.is_expanded()),
                Some(false),
                "{how:?}"
            );
            assert!(cached(cx, LIST).is_none(), "{how:?}");
            Ok(())
        })?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn snapshots_without_a_combobox_do_no_combobox_work() -> TestResult {
    let count = || COMBOBOX_INPUTS.with(std::cell::Cell::get);
    for unlinked in [true, false] {
        let fixture = Fixture {
            unlinked,
            ..Fixture::default()
        };
        with_combobox(&fixture, |cx, entity, _| {
            focus_input(cx, entity);
            let viewport = viewport(cx);
            let before = count();
            let link = cx.update(|window, cx| {
                let surface = entity.read(cx);
                let snapshot = Snapshot::build(
                    &surface.tree,
                    &surface.renderer,
                    viewport,
                    window.scale_factor(),
                );
                snapshot.combobox.is_some()
            });
            // Two inputs, a passive popover and a selectable list, yet without the
            // link no input takes the combobox path and the walk records no link.
            let linked = usize::from(!unlinked);
            assert_eq!(count() - before, linked, "unlinked: {unlinked}");
            assert_eq!(link, !unlinked);
            let tree = consumer(cx, entity);
            assert_eq!(
                node(&tree, INPUT).role(),
                if unlinked {
                    Role::TextInput
                } else {
                    Role::EditableComboBox
                }
            );
            assert_eq!(node(&tree, INPUT).has_popup().is_some(), !unlinked);
            Ok(())
        })?;
    }
    Ok(())
}
