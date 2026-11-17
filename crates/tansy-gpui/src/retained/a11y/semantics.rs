//! Declared semantics in the snapshot: roles, names, hints, states, transparency and
//! accessibility-hidden subtrees, checked through the consumer AccessKit runs.
use super::tests::{create, id, tree, update};
use super::*;
use accesskit::{Toggled, TreeId};
use tansy_core::{
    AccessibilityState, Batch, ImageProps, ImageRequest, ImageRequestId, ImageSource, Kind, Length,
    NonNegative, Op, Overflow, PROTOCOL_VERSION, Patch, PropsPatch, ResizeMode, Style,
    TextInputProps,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(super) fn text(value: &str) -> Option<AccessibilityText> {
    AccessibilityText::new(value.into()).unwrap_or_else(|error| unreachable!("test text: {error}"))
}

pub(super) fn declared(role: Option<AccessibilityRole>, label: Option<&str>) -> Accessibility {
    Accessibility {
        role,
        label: label.and_then(text),
        ..Accessibility::default()
    }
}

pub(super) fn with(declaration: Accessibility) -> Props {
    Props {
        accessibility: Some(Box::new(declaration)),
        ..Props::default()
    }
}

pub(super) fn view(props: Props) -> Kind {
    Kind::View(props)
}

pub(super) fn image(props: Props) -> Kind {
    Kind::Image(Box::new(ImageProps {
        props,
        source: ImageRequest {
            request: ImageRequestId::new(1)
                .unwrap_or_else(|error| unreachable!("test request: {error}")),
            value: ImageSource::Bundle("a.png".into()),
        }
        .into(),
        resize_mode: ResizeMode::Contain,
        load_start: false,
        load: false,
        error: false,
    }))
}

/// A paragraph with one raw string, under `parent`.
pub(super) fn paragraph(
    paragraph: u64,
    raw: u64,
    props: Props,
    content: &str,
    parent: u64,
) -> Vec<Op> {
    let mut ops = create(paragraph, Kind::Text(props), parent);
    ops.extend(create(raw, Kind::Raw(content.into()), paragraph));
    ops
}

pub(super) fn load(tree: &Tree, renderer: &Renderer) -> accesskit_consumer::Tree {
    accesskit_consumer::Tree::new(
        update(Snapshot::build(tree, renderer, Bounds::default(), 1.0)),
        true,
    )
}

pub(super) fn published(
    consumer: &accesskit_consumer::Tree,
    node: u64,
) -> Option<accesskit_consumer::Node<'_>> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), TreeId::ROOT)
}

pub(super) fn node(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    published(consumer, node).unwrap_or_else(|| unreachable!("node {node} is published"))
}

pub(super) fn children(consumer: &accesskit_consumer::Tree, parent: u64) -> Vec<u64> {
    node(consumer, parent)
        .children()
        .map(|child| child.locate().0.0)
        .collect()
}

/// The tree-local id of the consumer's focus.
fn focus(consumer: &accesskit_consumer::Tree) -> Option<u64> {
    consumer.state().focus().map(|node| node.locate().0.0)
}

#[test]
fn every_declared_role_publishes_its_catalogue_role() {
    use AccessibilityRole as Declared;
    // The research table (§4.3); `None` is transparent.
    let table = [
        (Declared::None, None),
        (Declared::Button, Some(Role::Button)),
        (Declared::Link, Some(Role::Link)),
        (Declared::Text, Some(Role::Label)),
        (Declared::Header, Some(Role::Heading)),
        (Declared::Image, Some(Role::Image)),
        (Declared::CheckBox, Some(Role::CheckBox)),
        (Declared::Switch, Some(Role::Switch)),
        (Declared::Radio, Some(Role::RadioButton)),
        (Declared::RadioGroup, Some(Role::RadioGroup)),
        (Declared::Tab, Some(Role::Tab)),
        (Declared::TabList, Some(Role::TabList)),
        (Declared::List, Some(Role::List)),
        (Declared::Menu, Some(Role::Menu)),
        (Declared::MenuItem, Some(Role::MenuItem)),
        (Declared::MenuItemCheckBox, Some(Role::MenuItemCheckBox)),
        (Declared::MenuItemRadio, Some(Role::MenuItemRadio)),
        (Declared::Toolbar, Some(Role::Toolbar)),
        (Declared::Alert, Some(Role::Alert)),
        (Declared::TextBox, Some(Role::TextInput)),
        (Declared::Dialog, Some(Role::Dialog)),
        (Declared::AlertDialog, Some(Role::AlertDialog)),
        (Declared::ComboBox, Some(Role::ComboBox)),
        (Declared::Grid, Some(Role::Grid)),
    ];
    let mut ops = Vec::new();
    for (offset, (role, _)) in (0..).zip(table) {
        // Pressable and focusable, so an ignored declaration would publish a Button.
        let mut props = with(declared(Some(role), Some("name")));
        props.press = true;
        props.focusable = true;
        ops.extend(create(65_536 + offset, view(props), 0));
    }
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    for (offset, (role, expected)) in (0..).zip(table) {
        let published = published(&consumer, 65_536 + offset);
        assert_eq!(
            published.as_ref().map(accesskit_consumer::Node::role),
            expected,
            "{role:?}"
        );
        if let Some(published) = published {
            let name = if expected == Some(Role::Label) {
                published.value()
            } else {
                published.label()
            };
            assert_eq!(name.as_deref(), Some("name"), "{role:?}");
            assert_eq!(
                published.level(),
                (expected == Some(Role::Heading)).then_some(1),
                "{role:?}"
            );
        }
    }
}

// accesskit_macos 0.26.3 src/node.rs:122 maps Grid to AXTable; :349-350 and
// :434-447, :1079-1108 advertise AXRows, AXSelectedRows and AXSelectedChildren from
// `items`, which keeps only item-like children (accesskit_consumer node.rs:903-915,
// :1036-1044). Button cells are not item-like, so those lists are empty.
#[test]
fn a_calendar_grid_publishes_grid_with_button_cells_through_the_consumer() -> TestResult {
    use tansy_core::{FocusGroup, FocusGroupActivation, FocusGroupOrientation};

    let mut grid = with(declared(
        Some(AccessibilityRole::Grid),
        Some("November 2026"),
    ));
    grid.focus_group = Some(
        FocusGroup::new(
            FocusGroupOrientation::Both,
            false,
            FocusGroupActivation::Automatic,
        )
        .with_columns(7)?,
    );
    let mut ops = create(65_536, view(grid), 0);
    for (offset, selected) in [(1, false), (2, true), (3, false)] {
        let mut cell = with(declared(
            Some(AccessibilityRole::Button),
            Some("Tuesday, November 17, 2026"),
        ));
        cell.press = true;
        cell.focusable = true;
        cell.accessibility
            .as_mut()
            .unwrap_or_else(|| unreachable!("cell has a declaration"))
            .state
            .selected = selected.then_some(true);
        // DateCalendar's cells are pressable, focusable paragraphs of the day number.
        // IDs are allocated in order: the cell, then its raw text.
        ops.extend(paragraph(
            65_535 + 2 * offset,
            65_536 + 2 * offset,
            cell,
            "17",
            65_536,
        ));
    }
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    let group = node(&consumer, 65_536);
    assert_eq!(group.role(), Role::Grid);
    assert_eq!(group.label().as_deref(), Some("November 2026"));
    assert!(group.is_container_with_selectable_children());
    assert_eq!(
        group
            .items(|_| accesskit_consumer::FilterResult::Include)
            .count(),
        0
    );
    assert_eq!(children(&consumer, 65_536), vec![65_537, 65_539, 65_541]);
    for (offset, selected) in [(1, None), (2, Some(true)), (3, None)] {
        let cell = node(&consumer, 65_535 + 2 * offset);
        assert_eq!(cell.role(), Role::Button);
        assert_eq!(cell.label().as_deref(), Some("Tuesday, November 17, 2026"));
        assert_eq!(cell.is_selected(), selected);
    }
    Ok(())
}

#[test]
fn none_is_transparent_and_nested_none_reparents_to_the_nearest_published_ancestor() {
    let none = || declared(Some(AccessibilityRole::None), Some("dropped"));
    let pressable = |declaration: Option<Accessibility>| Props {
        press: true,
        focusable: true,
        accessibility: declaration.map(Box::new),
        ..Props::default()
    };
    let mut ops = create(65_536, view(pressable(None)), 0);
    ops.extend(create(65_537, view(pressable(Some(none()))), 65_536));
    ops.extend(create(65_538, view(pressable(Some(none()))), 65_537));
    ops.extend(paragraph(65_539, 65_540, Props::default(), "Leaf", 65_538));
    ops.extend(paragraph(65_541, 65_542, with(none()), "Gone", 65_538));
    ops.extend(create(65_543, view(pressable(None)), 65_538));
    // A clipping container keeps its boundary but none of its declared semantics.
    let clip = Props {
        focus_group: Some(tansy_core::FocusGroup::new(
            tansy_core::FocusGroupOrientation::Vertical,
            true,
            tansy_core::FocusGroupActivation::Manual,
        )),
        style: Style {
            overflow: Some(Overflow::Hidden),
            ..Style::default()
        }
        .into(),
        ..with(Accessibility {
            hint: text("dropped"),
            state: AccessibilityState {
                disabled: true,
                ..AccessibilityState::default()
            },
            ..none()
        })
    };
    ops.extend(create(65_544, view(clip), 0));
    ops.extend(create(65_545, view(with(none())), 65_544));
    ops.extend(create(65_546, view(pressable(None)), 65_545));
    let tree = tree(ops);
    let mut renderer = Renderer::new(&tree, id(0));
    renderer.focus.target = Some(id(65_538));
    let consumer = load(&tree, &renderer);
    for transparent in [65_537, 65_538, 65_541, 65_545] {
        assert!(published(&consumer, transparent).is_none(), "{transparent}");
    }
    assert_eq!(children(&consumer, 65_536), [65_539, 65_543]);
    assert_eq!(node(&consumer, 65_539).value().as_deref(), Some("Leaf"));
    // The outer button is still named from its descendants, through both levels.
    assert_eq!(node(&consumer, 65_536).label().as_deref(), Some("Leaf"));
    let clip = node(&consumer, 65_544);
    assert_eq!(clip.role(), Role::Group);
    assert!(clip.clips_children());
    assert_eq!(clip.label(), None);
    assert_eq!(clip.description(), None);
    assert_eq!(clip.orientation(), None);
    assert!(!clip.is_disabled());
    assert_eq!(children(&consumer, 65_544), [65_546]);
    // A focused transparent node is not published; focus falls back to the host.
    assert_eq!(focus(&consumer), Some(1));
}

#[test]
fn accessibility_hidden_subtrees_and_their_focused_nodes_are_not_published() {
    let hidden = Accessibility {
        hidden: true,
        ..declared(Some(AccessibilityRole::Button), Some("hidden"))
    };
    let mut ops = create(
        65_536,
        view(Props {
            press: true,
            ..with(hidden.clone())
        }),
        0,
    );
    ops.extend(create(
        65_537,
        view(Props {
            focusable: true,
            ..Props::default()
        }),
        65_536,
    ));
    ops.extend(paragraph(65_538, 65_539, Props::default(), "Inner", 65_537));
    // Hidden from assistive technology only: a hidden Text leaf and input too.
    ops.extend(paragraph(65_540, 65_541, with(hidden.clone()), "Muted", 0));
    ops.extend(create(
        65_542,
        Kind::TextInput(Box::new(TextInputProps {
            props: with(hidden),
            ..TextInputProps::default()
        })),
        0,
    ));
    ops.extend(paragraph(65_543, 65_544, Props::default(), "Shown", 0));
    let tree = tree(ops);
    let mut renderer = Renderer::new(&tree, id(0));
    for target in [65_537, 65_542] {
        renderer.focus.target = Some(id(target));
        let consumer = load(&tree, &renderer);
        for omitted in [65_536, 65_537, 65_538, 65_540, 65_542] {
            assert!(published(&consumer, omitted).is_none(), "{omitted}");
        }
        assert_eq!(children(&consumer, 1), [65_543]);
        assert_eq!(focus(&consumer), Some(1));
    }
}

#[test]
fn menu_item_roles_publish_checked_state_as_toggled() {
    let item = |role, checked| Accessibility {
        state: AccessibilityState {
            checked,
            ..AccessibilityState::default()
        },
        ..declared(Some(role), Some("Item"))
    };
    let cases = [
        (
            AccessibilityRole::MenuItemCheckBox,
            Role::MenuItemCheckBox,
            Some(Checked::True),
        ),
        (
            AccessibilityRole::MenuItemCheckBox,
            Role::MenuItemCheckBox,
            Some(Checked::Mixed),
        ),
        (
            AccessibilityRole::MenuItemRadio,
            Role::MenuItemRadio,
            Some(Checked::False),
        ),
        (AccessibilityRole::MenuItemRadio, Role::MenuItemRadio, None),
    ];
    let mut ops = Vec::new();
    for (offset, (role, _, checked)) in (0..).zip(cases) {
        // Pressable, so an ignored role would publish a Button.
        let mut props = with(item(role, checked));
        props.press = true;
        ops.extend(create(65_536 + offset, view(props), 0));
    }
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    for (offset, (_, expected, checked)) in (0..).zip(cases) {
        let published = node(&consumer, 65_536 + offset);
        assert_eq!(published.role(), expected);
        assert_eq!(published.label().as_deref(), Some("Item"));
        assert_eq!(
            published.toggled(),
            checked.map(|checked| match checked {
                Checked::False => Toggled::False,
                Checked::True => Toggled::True,
                Checked::Mixed => Toggled::Mixed,
            })
        );
    }
}

#[test]
fn labels_hints_and_states_map_only_where_declared() {
    let checkbox = |checked, selected| Accessibility {
        hint: text("Toggles it"),
        state: AccessibilityState {
            disabled: true,
            busy: true,
            selected,
            checked,
            expanded: Some(false),
        },
        ..declared(Some(AccessibilityRole::CheckBox), Some("Option"))
    };
    let mut ops = create(
        65_536,
        view(with(checkbox(Some(Checked::Mixed), Some(false)))),
        0,
    );
    ops.extend(create(
        65_537,
        view(with(checkbox(Some(Checked::True), Some(true)))),
        0,
    ));
    ops.extend(create(
        65_538,
        view(with(checkbox(Some(Checked::False), None))),
        0,
    ));
    ops.extend(create(
        65_539,
        view(with(declared(Some(AccessibilityRole::CheckBox), None))),
        0,
    ));
    // State on an implicit role applies too.
    ops.extend(paragraph(
        65_540,
        65_541,
        with(Accessibility {
            hint: text("More"),
            state: AccessibilityState {
                expanded: Some(true),
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        }),
        "Details",
        0,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    for (node_id, toggled, selected) in [
        (65_536, Toggled::Mixed, Some(false)),
        (65_537, Toggled::True, Some(true)),
        (65_538, Toggled::False, None),
    ] {
        let published = node(&consumer, node_id);
        assert_eq!(published.role(), Role::CheckBox);
        assert_eq!(published.label().as_deref(), Some("Option"));
        assert_eq!(published.description().as_deref(), Some("Toggles it"));
        assert_eq!(published.toggled(), Some(toggled));
        assert_eq!(published.is_selected(), selected);
        assert!(published.is_disabled());
        assert!(published.is_busy());
        assert_eq!(published.data().is_expanded(), Some(false));
    }
    let bare = node(&consumer, 65_539);
    assert_eq!(bare.label(), None);
    assert_eq!(bare.description(), None);
    assert_eq!(bare.toggled(), None);
    assert_eq!(bare.is_selected(), None);
    assert_eq!(bare.data().is_expanded(), None);
    assert!(!bare.is_disabled());
    assert!(!bare.is_busy());
    let details = node(&consumer, 65_540);
    assert_eq!(details.role(), Role::Label);
    assert_eq!(details.value().as_deref(), Some("Details"));
    assert_eq!(details.description().as_deref(), Some("More"));
    assert_eq!(details.data().is_expanded(), Some(true));
    assert_eq!(details.toggled(), None);
}

#[test]
fn buttons_are_named_from_descendants_unless_a_label_is_declared() {
    let button = |declaration: Option<Accessibility>| Props {
        press: true,
        accessibility: declaration.map(Box::new),
        ..Props::default()
    };
    let mut ops = create(65_536, view(button(None)), 0);
    ops.extend(paragraph(65_537, 65_538, Props::default(), "Save", 65_536));
    ops.extend(create(
        65_539,
        view(button(Some(declared(None, Some("Store"))))),
        0,
    ));
    ops.extend(paragraph(65_540, 65_541, Props::default(), "Save", 65_539));
    // A labelled Text replaces its visible text, for itself and for the button.
    ops.extend(create(65_542, view(button(None)), 0));
    ops.extend(paragraph(
        65_543,
        65_544,
        with(declared(None, Some("Disk"))),
        "Save",
        65_542,
    ));
    // Labelled images name buttons alongside text.
    ops.extend(create(65_545, view(button(None)), 0));
    ops.extend(create(
        65_546,
        image(with(declared(None, Some("Icon")))),
        65_545,
    ));
    ops.extend(paragraph(65_547, 65_548, Props::default(), "Open", 65_545));
    // A non-Label role on a paragraph carries the text as its name.
    ops.extend(paragraph(
        65_549,
        65_550,
        with(declared(Some(AccessibilityRole::Header), None)),
        "Title",
        0,
    ));
    ops.extend(paragraph(
        65_551,
        65_552,
        with(declared(Some(AccessibilityRole::Header), Some("Chapter"))),
        "Title",
        0,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    let name = |node_id| node(&consumer, node_id).label();
    assert_eq!(name(65_536).as_deref(), Some("Save"));
    assert_eq!(name(65_539).as_deref(), Some("Store"));
    assert_eq!(name(65_542).as_deref(), Some("Disk"));
    assert_eq!(node(&consumer, 65_543).value().as_deref(), Some("Disk"));
    assert_eq!(name(65_545).as_deref(), Some("Icon Open"));
    for (heading, expected) in [(65_549, "Title"), (65_551, "Chapter")] {
        let heading = node(&consumer, heading);
        assert_eq!(heading.role(), Role::Heading);
        assert_eq!(heading.label().as_deref(), Some(expected));
        assert_eq!(heading.value(), None);
    }
}

#[test]
fn an_unlabelled_switch_is_named_by_its_subtree_text_and_a_labelled_one_keeps_its_label() {
    // The Switch component's shape: a pressable switch holding a track, a thumb and
    // its label text, with a mark that is hidden from assistive technology.
    let switch = |label: Option<&str>, checked| {
        let mut props = with(Accessibility {
            state: AccessibilityState {
                checked: Some(checked),
                ..AccessibilityState::default()
            },
            ..declared(Some(AccessibilityRole::Switch), label)
        });
        props.press = true;
        props.focusable = true;
        props
    };
    let hidden = with(Accessibility {
        hidden: true,
        ..Accessibility::default()
    });
    let mut ops = create(65_536, view(switch(None, Checked::True)), 0);
    ops.extend(create(65_537, view(Props::default()), 65_536));
    ops.extend(create(65_538, view(Props::default()), 65_537));
    ops.extend(paragraph(65_539, 65_540, hidden, "I", 65_536));
    ops.extend(paragraph(65_541, 65_542, Props::default(), "Wi-Fi", 65_536));
    ops.extend(create(
        65_543,
        view(switch(Some("Network"), Checked::False)),
        0,
    ));
    ops.extend(paragraph(65_544, 65_545, Props::default(), "Wi-Fi", 65_543));
    // Nothing to summarize publishes no name rather than an empty one.
    ops.extend(create(65_546, view(switch(None, Checked::False)), 0));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    for (switch, name, toggled) in [
        (65_536, Some("Wi-Fi"), Toggled::True),
        (65_543, Some("Network"), Toggled::False),
        (65_546, None, Toggled::False),
    ] {
        let published = node(&consumer, switch);
        assert_eq!(published.role(), Role::Switch);
        assert_eq!(published.label().as_deref(), name, "{switch}");
        assert_eq!(published.toggled(), Some(toggled), "{switch}");
    }
    // A checkbox is still named by the consumer from its descendants, not by a summary.
    let mut ops = create(
        65_536,
        view(with(declared(Some(AccessibilityRole::CheckBox), None))),
        0,
    );
    ops.extend(paragraph(
        65_537,
        65_538,
        Props::default(),
        "Remember",
        65_536,
    ));
    let tree = super::tests::tree(ops);
    let checkbox = Snapshot::build(&tree, &Renderer::new(&tree, id(0)), Bounds::default(), 1.0);
    let published = checkbox
        .entries
        .first()
        .unwrap_or_else(|| unreachable!("the checkbox is published"));
    assert_eq!(published.node.role(), Role::CheckBox);
    assert_eq!(published.node.label(), None);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert_eq!(node(&consumer, 65_536).label().as_deref(), Some("Remember"));
}

#[test]
fn images_and_text_inputs_publish_their_roles() {
    let input = |declaration: Option<Accessibility>| {
        Kind::TextInput(Box::new(TextInputProps {
            props: Props {
                accessibility: declaration.map(Box::new),
                ..Props::default()
            },
            default_value: "draft".into(),
            ..TextInputProps::default()
        }))
    };
    let mut ops = create(65_536, image(Props::default()), 0);
    ops.extend(create(65_537, image(with(declared(None, Some("Logo")))), 0));
    ops.extend(create(
        65_538,
        image(with(declared(Some(AccessibilityRole::Image), None))),
        0,
    ));
    ops.extend(create(
        65_539,
        image(Props {
            press: true,
            ..with(declared(None, Some("Play")))
        }),
        0,
    ));
    ops.extend(create(65_540, input(None), 0));
    ops.extend(create(
        65_541,
        input(Some(declared(
            Some(AccessibilityRole::TextBox),
            Some("Name"),
        ))),
        0,
    ));
    ops.extend(create(
        65_542,
        view(with(declared(Some(AccessibilityRole::TextBox), None))),
        0,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert!(published(&consumer, 65_536).is_none());
    let role_and_name = |node_id| {
        let published = node(&consumer, node_id);
        (published.role(), published.label())
    };
    assert_eq!(role_and_name(65_537), (Role::Image, Some("Logo".into())));
    assert_eq!(role_and_name(65_538), (Role::Image, None));
    assert_eq!(role_and_name(65_539), (Role::Button, Some("Play".into())));
    assert_eq!(role_and_name(65_540), (Role::TextInput, None));
    assert_eq!(
        role_and_name(65_541),
        (Role::TextInput, Some("Name".into()))
    );
    for field in [65_540, 65_541] {
        assert_eq!(node(&consumer, field).value().as_deref(), Some("draft"));
    }
    assert_eq!(role_and_name(65_542), (Role::TextInput, None));
    assert_eq!(node(&consumer, 65_542).value(), None);
}

pub(super) fn apply(
    tree: &mut Tree,
    renderer: &mut Renderer,
    ops: Vec<Op>,
) -> super::super::Counters {
    let before = renderer.counters();
    let changes = tree
        .apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
        .unwrap_or_else(|error| unreachable!("test batch: {error}"));
    renderer.apply(tree, &changes);
    renderer.counters() - before
}

#[test]
fn a_labelled_or_hinted_view_without_a_role_publishes_as_a_group() {
    let mut ops = create(65_536, view(with(declared(None, Some("Summary")))), 0);
    ops.extend(create(
        65_537,
        view(with(Accessibility {
            hint: text("Totals for this month"),
            ..Accessibility::default()
        })),
        0,
    ));
    ops.extend(create(65_538, view(Props::default()), 0));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    let summary = node(&consumer, 65_536);
    assert_eq!(
        (summary.role(), summary.label()),
        (Role::Group, Some("Summary".into()))
    );
    assert_eq!(node(&consumer, 65_537).role(), Role::Group);
    assert!(published(&consumer, 65_538).is_none());
}

#[test]
fn paragraph_text_is_published_from_its_cache_and_reread_only_on_text_change() {
    let mut tree = tree(paragraph(65_536, 65_537, Props::default(), "one", 0));
    let renderer = Renderer::new(&tree, id(0));
    let value = |tree: &Tree, renderer: &Renderer| node(&load(tree, renderer), 65_536).value();
    let before = renderer.counters();
    for _ in 0..3 {
        assert_eq!(value(&tree, &renderer).as_deref(), Some("one"));
    }
    assert_eq!(
        renderer.counters() - before,
        super::super::Counters::default()
    );
    // Changed in core but not yet in derived state: the snapshot does not walk the
    // inline subtree, so it still publishes the cached text.
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Text {
            id: id(65_537),
            text: "two".into(),
        }],
    })
    .unwrap_or_else(|error| unreachable!("test batch: {error}"));
    assert_eq!(value(&tree, &renderer).as_deref(), Some("one"));
    let mut renderer = Renderer::new(&tree, id(0));
    assert_eq!(value(&tree, &renderer).as_deref(), Some("two"));
    let work = apply(
        &mut tree,
        &mut renderer,
        vec![Op::Text {
            id: id(65_537),
            text: "three".into(),
        }],
    );
    assert_eq!(work.paragraphs, 1);
    assert_eq!(value(&tree, &renderer).as_deref(), Some("three"));
    let work = apply(
        &mut tree,
        &mut renderer,
        vec![Op::Patch {
            id: id(65_536),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(declared(None, Some("label"))))),
                ..PropsPatch::default()
            },
        }],
    );
    assert_eq!(work, super::super::Counters::default());
    assert_eq!(value(&tree, &renderer).as_deref(), Some("label"));
}

mod random {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashMap;
    use tansy_core::{NodeKind, NodeRef};

    const FIRST: u64 = 65_536;

    #[derive(Clone, Debug)]
    struct Step {
        action: u8,
        node: u16,
        other: u16,
        bits: u16,
    }

    fn step() -> impl Strategy<Value = Step> {
        (0u8..8, any::<u16>(), any::<u16>(), any::<u16>()).prop_map(
            |(action, node, other, bits)| Step {
                action,
                node,
                other,
                bits,
            },
        )
    }

    fn declaration(bits: u16) -> Accessibility {
        let roles = [
            None,
            Some(AccessibilityRole::None),
            Some(AccessibilityRole::Button),
            Some(AccessibilityRole::Text),
            Some(AccessibilityRole::Header),
            Some(AccessibilityRole::CheckBox),
            Some(AccessibilityRole::List),
            Some(AccessibilityRole::TextBox),
        ];
        let checked = [
            None,
            Some(Checked::False),
            Some(Checked::True),
            Some(Checked::Mixed),
        ];
        let pick = |shift: u16, mask: u16| usize::from((bits >> shift) & mask);
        Accessibility {
            live: None,
            role: roles.get(pick(0, 7)).copied().flatten(),
            label: (bits & 8 != 0).then(|| text("label")).flatten(),
            hint: (bits & 16 != 0).then(|| text("hint")).flatten(),
            tooltip: (bits & 0x8000 != 0).then(|| text("tip")).flatten(),
            // The snapshot does not publish values yet (PICK-P3a).
            value: None,
            // Rarer than the rest so most subtrees stay published.
            hidden: bits & 0xE0 == 0xE0,
            state: AccessibilityState {
                disabled: bits & 0x100 != 0,
                busy: false,
                selected: (bits & 0x200 != 0).then_some(bits & 0x400 != 0),
                checked: checked.get(pick(11, 3)).copied().flatten(),
                expanded: (bits & 0x2000 != 0).then_some(bits & 0x4000 != 0),
            },
        }
    }

    fn random_props(bits: u16, other: u16) -> Props {
        Props {
            press: other & 1 != 0,
            focusable: other & 2 != 0,
            hidden: other & 0x1C == 0x1C,
            style: Style {
                overflow: (other & 0x20 != 0).then_some(Overflow::Hidden),
                width: Some(Length::Points(
                    NonNegative::new(10.0).unwrap_or_else(|error| unreachable!("{error}")),
                )),
                ..Style::default()
            }
            .into(),
            accessibility: (other & 0x40 != 0).then(|| Box::new(declaration(bits))),
            ..Props::default()
        }
    }

    fn kind(step: &Step) -> Kind {
        let props = random_props(step.bits, step.other);
        match step.other >> 8 & 7 {
            0..=2 => Kind::View(props),
            3 | 4 => Kind::Text(props),
            5 => Kind::Raw("raw".into()),
            6 => image(props),
            _ => Kind::TextInput(Box::new(TextInputProps {
                props,
                ..TextInputProps::default()
            })),
        }
    }

    struct Model {
        tree: Tree,
        renderer: Renderer,
        consumer: Option<accesskit_consumer::Tree>,
        next: u64,
    }

    impl Model {
        fn live(&self) -> Vec<NodeId> {
            (FIRST..self.next)
                .map(id)
                .filter(|&node| self.tree.get(node).is_some())
                .collect()
        }

        fn pick(&self, choice: u16, include_root: bool) -> Option<NodeId> {
            let mut live = self.live();
            if include_root {
                live.push(id(0));
            }
            let len = live.len();
            (len > 0).then(|| live.swap_remove(usize::from(choice) % len))
        }

        fn ops(&mut self, step: &Step) -> Vec<Op> {
            match step.action {
                0 | 1 => {
                    let node = id(self.next);
                    self.next += 1;
                    let mut ops = vec![Op::Create {
                        id: node,
                        kind: kind(step),
                    }];
                    ops.extend(self.pick(step.node, true).map(|parent| Op::Append {
                        parent,
                        child: node,
                    }));
                    ops
                }
                2 | 3 => self
                    .pick(step.node, false)
                    .map(|node| Op::Patch {
                        id: node,
                        props: PropsPatch {
                            accessibility: Some(Box::new(if step.other.is_multiple_of(4) {
                                Patch::Reset
                            } else {
                                Patch::Set(declaration(step.bits))
                            })),
                            ..PropsPatch::default()
                        },
                    })
                    .into_iter()
                    .collect(),
                4 => self
                    .pick(step.node, false)
                    .map(|node| Op::Patch {
                        id: node,
                        props: PropsPatch {
                            hidden: Patch::Set(step.bits & 1 != 0),
                            press: Patch::Set(step.bits & 2 != 0),
                            focusable: Patch::Set(step.bits & 4 != 0),
                            ..PropsPatch::default()
                        },
                    })
                    .into_iter()
                    .collect(),
                5 => {
                    // Detach then move under another node; invalid moves are rejected.
                    let Some(node) = self.pick(step.node, false) else {
                        return Vec::new();
                    };
                    let parent = self
                        .tree
                        .get(node)
                        .and_then(NodeRef::parent)
                        .map(NodeRef::id);
                    let mut ops: Vec<_> = parent
                        .map(|parent| Op::Remove {
                            parent,
                            child: node,
                        })
                        .into_iter()
                        .collect();
                    if step.bits & 1 == 0 {
                        ops.extend(self.pick(step.other, true).map(|parent| Op::Append {
                            parent,
                            child: node,
                        }));
                    }
                    ops
                }
                6 => self
                    .pick(step.node, false)
                    .filter(|&node| {
                        self.tree
                            .get(node)
                            .is_some_and(|node| node.parent().is_none())
                    })
                    .map(|node| Op::Destroy { id: node })
                    .into_iter()
                    .collect(),
                _ => {
                    self.renderer.focus.target = self.pick(step.node, false);
                    Vec::new()
                }
            }
        }

        /// The snapshot is a valid AccessKit tree and publishes only what it may.
        fn check(&mut self) -> Result<(), TestCaseError> {
            let snapshot = Snapshot::build(&self.tree, &self.renderer, Bounds::default(), 1.0);
            let focus = snapshot.focus.map(|index| {
                snapshot
                    .entries
                    .get(index.0)
                    .unwrap_or_else(|| unreachable!("focus index"))
                    .id
            });
            let update = update(snapshot);
            let mut parents: HashMap<accesskit::NodeId, usize> = HashMap::new();
            for (_, node) in &update.nodes {
                for &child in node.children() {
                    *parents.entry(child).or_default() += 1;
                }
            }
            let ids: HashMap<_, _> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
            prop_assert_eq!(ids.len(), update.nodes.len(), "unique node ids");
            for (&child, &count) in &parents {
                prop_assert_eq!(count, 1, "single parent for {:?}", child);
                prop_assert!(ids.contains_key(&child), "no dangling child {:?}", child);
            }
            for (&node_id, node) in &ids {
                prop_assert!(
                    node_id == accesskit::NodeId(0) || parents.contains_key(&node_id),
                    "no orphan {:?}",
                    node_id
                );
                if node_id.0 >= FIRST {
                    self.check_publishable(id(node_id.0), node)?;
                }
            }
            prop_assert_eq!(
                focus,
                self.renderer
                    .focus
                    .target
                    .filter(|target| { ids.contains_key(&accesskit::NodeId(target.get())) })
            );
            // Successive frames go through the same diff the platform adapter runs.
            match &mut self.consumer {
                Some(consumer) => {
                    consumer.update_and_process_changes(
                        update,
                        &mut super::super::tests::Changes::default(),
                    );
                }
                None => self.consumer = Some(accesskit_consumer::Tree::new(update, true)),
            }
            Ok(())
        }

        fn check_publishable(&self, node: NodeId, published: &Node) -> Result<(), TestCaseError> {
            let core = self
                .tree
                .get(node)
                .unwrap_or_else(|| unreachable!("published nodes are live"));
            prop_assert!(
                !matches!(core.kind(), NodeKind::Element(Kind::Raw(_)))
                    && !matches!(
                        core.parent().map(NodeRef::kind),
                        Some(NodeKind::Element(Kind::Text(_)))
                    ),
                "{:?} owns no derived state",
                node
            );
            let mut cursor = Some(core);
            while let Some(ancestor) = cursor {
                let declaration = props(ancestor).and_then(|props| props.accessibility.as_deref());
                prop_assert!(
                    !props(ancestor).is_some_and(|props| props.hidden)
                        && !declaration.is_some_and(|declaration| declaration.hidden),
                    "{:?} is inside hidden {:?}",
                    node,
                    ancestor.id()
                );
                if ancestor.parent().is_none() {
                    prop_assert_eq!(ancestor.id(), id(0), "{:?} is attached", node);
                }
                cursor = ancestor.parent();
            }
            let declaration = props(core).and_then(|props| props.accessibility.as_deref());
            if declaration.and_then(|declaration| declaration.role) == Some(AccessibilityRole::None)
            {
                // Only a clip boundary survives `none`, and it carries no semantics.
                prop_assert!(published.clips_children());
                prop_assert_eq!(published.role(), Role::Group);
                prop_assert_eq!(published.label(), None);
                prop_assert_eq!(published.description(), None);
            } else if let Some(tooltip) =
                declaration.and_then(|declaration| declaration.tooltip.as_ref())
            {
                // A published tooltip is either the name (the hint, if any, still
                // describes) or the description (unless a hint wins), never both.
                let hint = declaration.and_then(|declaration| declaration.hint.as_ref());
                let named = published.label() == Some(tooltip.as_str());
                let description = published.description();
                prop_assert_eq!(
                    description,
                    if named {
                        hint.map(AccessibilityText::as_str)
                    } else {
                        Some(hint.unwrap_or(tooltip).as_str())
                    },
                    "{:?} publishes its tooltip once",
                    node
                );
            }
            prop_assert!(
                published.role() != Role::Tooltip,
                "{:?} is not a bubble",
                node
            );
            Ok(())
        }
    }

    fn run(steps: &[Step]) -> Result<(), TestCaseError> {
        let tree = tree(Vec::new());
        let renderer = Renderer::new(&tree, id(0));
        let mut model = Model {
            tree,
            renderer,
            consumer: None,
            next: FIRST,
        };
        model.check()?;
        for step in steps {
            let ops = model.ops(step);
            if let Ok(changes) = model.tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops,
            }) {
                model.renderer.apply(&model.tree, &changes);
            }
            model.check()?;
        }
        Ok(())
    }

    #[test]
    fn random_patch_sequences_keep_the_published_tree_valid() -> TestResult {
        let config = ProptestConfig {
            cases: 128,
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x6131_3179_6331),
            failure_persistence: None,
            ..ProptestConfig::default()
        };
        proptest::test_runner::TestRunner::new(config)
            .run(&prop::collection::vec(step(), 1..120), |steps| run(&steps))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[test]
fn activity_indicator_publishes_indeterminate_progress_only_while_running() {
    let mut ops = Vec::new();
    for (offset, animating, role, label) in [
        (0, true, None, None),
        (1, false, None, None),
        (2, true, None, Some("Loading results")),
        (3, false, None, Some("Results paused")),
        (4, true, Some(AccessibilityRole::Image), Some("Working")),
        (5, false, Some(AccessibilityRole::Image), None),
        (6, true, Some(AccessibilityRole::None), Some("Suppressed")),
    ] {
        ops.extend(create(
            65_536 + offset,
            Kind::ActivityIndicator(Box::new(tansy_core::ActivityIndicatorProps {
                props: with(declared(role, label)),
                animating,
            })),
            0,
        ));
    }
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    let running = node(&consumer, 65_536);
    assert_eq!(running.role(), Role::ProgressIndicator);
    assert_eq!(running.numeric_value(), None);
    assert_eq!(running.value(), None);
    assert_eq!(running.label(), None);
    assert!(published(&consumer, 65_537).is_none());
    let named = node(&consumer, 65_538);
    assert_eq!(named.role(), Role::ProgressIndicator);
    assert_eq!(named.label().as_deref(), Some("Loading results"));
    assert_eq!(named.numeric_value(), None);
    let stopped = node(&consumer, 65_539);
    assert_eq!(stopped.role(), Role::Group);
    assert_eq!(stopped.label().as_deref(), Some("Results paused"));
    assert_eq!(node(&consumer, 65_540).role(), Role::Image);
    assert_eq!(node(&consumer, 65_541).role(), Role::Image);
    assert!(published(&consumer, 65_542).is_none());
}

#[test]
fn activity_indicator_animating_patches_update_semantics_without_a_cached_role() {
    let mut tree = tree(create(65_536, Kind::ActivityIndicator(Box::default()), 0));
    let mut renderer = Renderer::new(&tree, id(0));
    for (animating, expected) in [
        (Patch::Keep, Some(Role::ProgressIndicator)),
        (Patch::Set(false), None),
        (Patch::Reset, Some(Role::ProgressIndicator)),
    ] {
        apply(
            &mut tree,
            &mut renderer,
            vec![Op::Patch {
                id: id(65_536),
                props: PropsPatch {
                    animating,
                    ..PropsPatch::default()
                },
            }],
        );
        let consumer = load(&tree, &renderer);
        assert_eq!(
            published(&consumer, 65_536).map(|node| node.role()),
            expected
        );
    }
}

#[test]
fn stopped_or_explicitly_transparent_indicator_needs_no_accessibility_clip_boundary() {
    let mut ops = Vec::new();
    for (offset, animating, role) in [(0, false, None), (1, true, Some(AccessibilityRole::None))] {
        ops.extend(create(
            65_536 + offset,
            Kind::ActivityIndicator(Box::new(tansy_core::ActivityIndicatorProps {
                props: Props {
                    style: Style {
                        overflow: Some(Overflow::Hidden),
                        ..Style::default()
                    }
                    .into(),
                    ..with(declared(role, None))
                },
                animating,
            })),
            0,
        ));
    }
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert!(published(&consumer, 65_536).is_none());
    assert!(published(&consumer, 65_537).is_none());
}

/// A pressable `button` View holding one paragraph, as JS `Pressable` emits it.
fn button(value: u64, raw: u64, label: &str, parent: u64) -> Vec<Op> {
    let mut ops = create(
        value,
        view(Props {
            press: true,
            ..with(declared(Some(AccessibilityRole::Button), None))
        }),
        parent,
    );
    ops.extend(paragraph(raw, raw + 1, Props::default(), label, value));
    ops
}

#[test]
fn an_unlabelled_header_view_is_named_by_its_content_and_a_button_by_the_consumer() {
    let header = || view(with(declared(Some(AccessibilityRole::Header), None)));
    // The gallery's section header: a title paragraph and a nested action button.
    let mut ops = create(65_536, header(), 0);
    ops.extend(paragraph(
        65_537,
        65_538,
        Props::default(),
        "Section 2",
        65_536,
    ));
    ops.extend(button(65_539, 65_540, "Mark section 2", 65_536));
    // A declared label wins over the content.
    ops.extend(create(
        65_542,
        view(with(declared(
            Some(AccessibilityRole::Header),
            Some("Chapter"),
        ))),
        0,
    ));
    ops.extend(paragraph(65_543, 65_544, Props::default(), "Title", 65_542));
    // Content is paragraphs and labelled non-controls, in tree order, through
    // transparent Views. Hidden text and every kind of control are skipped.
    let hidden = with(Accessibility {
        hidden: true,
        ..Accessibility::default()
    });
    let icon = with(declared(None, Some("Star")));
    ops.extend(create(65_545, header(), 0));
    ops.extend(create(65_546, image(icon), 65_545));
    ops.extend(create(65_547, view(Props::default()), 65_545));
    ops.extend(paragraph(
        65_548,
        65_549,
        Props::default(),
        "Favourites",
        65_547,
    ));
    ops.extend(paragraph(65_550, 65_551, hidden, "Muted", 65_545));
    let focusable = Props {
        focusable: true,
        ..Props::default()
    };
    ops.extend(create(65_552, view(focusable), 65_545));
    ops.extend(paragraph(65_553, 65_554, Props::default(), "Card", 65_552));
    let field = TextInputProps {
        default_value: "draft".into(),
        ..TextInputProps::default()
    };
    ops.extend(create(65_555, Kind::TextInput(Box::new(field)), 65_545));
    ops.extend(create(
        65_556,
        view(with(declared(Some(AccessibilityRole::Link), Some("More")))),
        65_545,
    ));
    // A header with no content publishes no name rather than an empty one.
    ops.extend(create(65_557, header(), 0));
    // A header paragraph already names itself from its own text.
    ops.extend(paragraph(
        65_558,
        65_559,
        with(declared(Some(AccessibilityRole::Header), None)),
        "Inline",
        0,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    for (heading, name) in [
        (65_536, Some("Section 2")),
        (65_542, Some("Chapter")),
        (65_545, Some("Star Favourites")),
        (65_557, None),
        (65_558, Some("Inline")),
    ] {
        let published = node(&consumer, heading);
        assert_eq!(published.role(), Role::Heading, "{heading}");
        assert_eq!(published.label().as_deref(), name, "{heading}");
    }
    // The title is published as the heading's name and still as its child text.
    assert_eq!(children(&consumer, 65_536), [65_537, 65_539]);
    assert_eq!(
        node(&consumer, 65_537).value().as_deref(),
        Some("Section 2")
    );
    // A button publishes no name of its own: the consumer names it from its
    // descendant text, so this change leaves it alone.
    let snapshot = Snapshot::build(&tree, &Renderer::new(&tree, id(0)), Bounds::default(), 1.0);
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.id == id(65_539))
        .unwrap_or_else(|| unreachable!("the button is published"));
    assert_eq!(entry.node.role(), Role::Button);
    assert_eq!(entry.node.label(), None);
    assert_eq!(
        node(&consumer, 65_539).label().as_deref(),
        Some("Mark section 2")
    );
}

#[test]
fn heading_names_are_derived_once_per_tree_revision() {
    let mut ops = create(
        65_536,
        view(with(declared(Some(AccessibilityRole::Header), None))),
        0,
    );
    ops.extend(paragraph(65_537, 65_538, Props::default(), "One", 65_536));
    let mut tree = tree(ops);
    let mut renderer = Renderer::new(&tree, id(0));
    let name = |tree: &Tree, renderer: &Renderer| node(&load(tree, renderer), 65_536).label();
    assert_eq!(name(&tree, &renderer).as_deref(), Some("One"));
    // Replace the derived name behind the cache's back: a later build at the same
    // revision publishes it, so it read the cache rather than the subtree.
    let mut headings = renderer.a11y_cache.contents.take();
    assert_eq!(headings.revision, Some(tree.revision()));
    assert_eq!(headings.names.len(), 1);
    headings.names.insert(id(65_536), "Cached".into());
    renderer.a11y_cache.contents.set(headings);
    assert_eq!(name(&tree, &renderer).as_deref(), Some("Cached"));
    // Any accepted batch, even one that leaves the heading alone, invalidates it.
    apply(&mut tree, &mut renderer, Vec::new());
    assert_eq!(name(&tree, &renderer).as_deref(), Some("One"));
    apply(
        &mut tree,
        &mut renderer,
        vec![Op::Text {
            id: id(65_538),
            text: "Two".into(),
        }],
    );
    assert_eq!(name(&tree, &renderer).as_deref(), Some("Two"));
    // A declared label is never cached: it is the name as declared.
    apply(
        &mut tree,
        &mut renderer,
        vec![Op::Patch {
            id: id(65_536),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(declared(
                    Some(AccessibilityRole::Header),
                    Some("Declared"),
                )))),
                ..PropsPatch::default()
            },
        }],
    );
    assert_eq!(name(&tree, &renderer).as_deref(), Some("Declared"));
}

// accesskit_macos 0.26.3 src/node.rs:57,147,165-166,276 maps these roles;
// :324-331 reads radio toggled and tab selected for AXValue; :610-619 reads orientation.
#[test]
fn focus_groups_publish_radio_checked_and_tab_selected_through_the_consumer() {
    use tansy_core::{FocusGroup, FocusGroupActivation, FocusGroupOrientation};

    for (group_role, item_role, native_group, native_item) in [
        (
            AccessibilityRole::RadioGroup,
            AccessibilityRole::Radio,
            Role::RadioGroup,
            Role::RadioButton,
        ),
        (
            AccessibilityRole::TabList,
            AccessibilityRole::Tab,
            Role::TabList,
            Role::Tab,
        ),
    ] {
        for (orientation, expected) in [
            (
                FocusGroupOrientation::Horizontal,
                Some(accesskit::Orientation::Horizontal),
            ),
            (
                FocusGroupOrientation::Vertical,
                Some(accesskit::Orientation::Vertical),
            ),
            (FocusGroupOrientation::Both, None),
        ] {
            let mut group = with(declared(Some(group_role), Some("Options")));
            group.focus_group = Some(FocusGroup::new(
                orientation,
                true,
                FocusGroupActivation::Manual,
            ));
            let mut ops = create(65_536, view(group), 0);
            for (offset, value) in [(1, Some(false)), (2, Some(true)), (3, None)] {
                let mut item = with(declared(Some(item_role), Some("Option")));
                item.press = true;
                item.focusable = true;
                let declaration = item
                    .accessibility
                    .as_mut()
                    .unwrap_or_else(|| unreachable!("item has a declaration"));
                if item_role == AccessibilityRole::Radio {
                    declaration.state.checked = value.map(|checked| {
                        if checked {
                            Checked::True
                        } else {
                            Checked::False
                        }
                    });
                } else {
                    declaration.state.selected = value;
                }
                ops.extend(create(65_536 + offset, view(item), 65_536));
            }
            let tree = tree(ops);
            let consumer = load(&tree, &Renderer::new(&tree, id(0)));
            let group = node(&consumer, 65_536);
            assert_eq!(group.role(), native_group);
            assert_eq!(group.data().orientation(), expected);
            // The consumer supplies horizontal for a TabList when the raw field is absent.
            let effective_orientation = expected.or_else(|| {
                (native_group == Role::TabList).then_some(accesskit::Orientation::Horizontal)
            });
            assert_eq!(group.orientation(), effective_orientation);
            assert_eq!(children(&consumer, 65_536), vec![65_537, 65_538, 65_539]);
            for (offset, value) in [(1, Some(false)), (2, Some(true)), (3, None)] {
                let item = node(&consumer, 65_536 + offset);
                assert_eq!(item.role(), native_item);
                assert_eq!(item.label().as_deref(), Some("Option"));
                assert_eq!(item.orientation(), None);
                if item_role == AccessibilityRole::Radio {
                    assert_eq!(
                        item.toggled(),
                        value.map(|checked| if checked {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                    );
                    assert_eq!(item.is_selected(), None);
                } else {
                    assert_eq!(item.is_selected(), value);
                    assert_eq!(item.toggled(), None);
                }
            }
        }
    }
}

#[test]
fn live_views_publish_without_a_role_label_value_or_geometry() {
    for (live, expected) in [
        (AccessibilityLive::Polite, accesskit::Live::Polite),
        (AccessibilityLive::Assertive, accesskit::Live::Assertive),
    ] {
        let mut ops = create(
            65_536,
            view(with(Accessibility {
                live: Some(live),
                ..Default::default()
            })),
            0,
        );
        ops.extend(create(65_537, view(Props::default()), 0));
        let tree = tree(ops);
        let consumer = load(&tree, &Renderer::new(&tree, id(0)));
        let region = node(&consumer, 65_536);
        assert_eq!(region.role(), Role::Group);
        assert_eq!(region.live(), expected);
        assert_eq!(region.value(), None);
        assert_eq!(region.label(), None);
        assert_eq!(
            accesskit_consumer::common_filter(&region),
            accesskit_consumer::FilterResult::Include
        );
        assert!(published(&consumer, 65_537).is_none());
    }
}

/// Observe the consumer callback used by `accesskit_macos` 0.26.3 event.rs:297-306.
/// Its event generator and queued announcements are private; this checks the exact
/// live/value predicate at that boundary without posting an `AppKit` notification.
#[derive(Default)]
struct LiveAnnouncements(Vec<String>);

impl accesskit_consumer::TreeChangeHandler for LiveAnnouncements {
    fn node_added(&mut self, node: &accesskit_consumer::Node<'_>) {
        if accesskit_consumer::common_filter(node) == accesskit_consumer::FilterResult::Include
            && node.live() != accesskit::Live::Off
            && let Some(value) = node.value()
        {
            self.0.push(value);
        }
    }

    fn node_updated(
        &mut self,
        old: &accesskit_consumer::Node<'_>,
        new: &accesskit_consumer::Node<'_>,
    ) {
        if accesskit_consumer::common_filter(new) == accesskit_consumer::FilterResult::Include
            && new.live() != accesskit::Live::Off
            && (new.value() != old.value()
                || new.live() != old.live()
                || accesskit_consumer::common_filter(old)
                    != accesskit_consumer::FilterResult::Include)
            && let Some(value) = new.value()
        {
            self.0.push(value);
        }
    }

    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::Node<'_>>,
        _: Option<&accesskit_consumer::Node<'_>>,
    ) {
    }

    fn node_removed(&mut self, _: &accesskit_consumer::Node<'_>) {}
}

#[test]
fn live_value_changes_reach_the_macos_announcement_predicate_in_the_consumer() {
    for live in [AccessibilityLive::Polite, AccessibilityLive::Assertive] {
        let declaration = |value: Option<&str>, label: Option<&str>| Accessibility {
            live: Some(live),
            label: label.and_then(text),
            value: value
                .and_then(text)
                .map(tansy_core::AccessibilityValue::text),
            ..Default::default()
        };
        let mut tree = tree(create(65_536, view(with(declaration(None, None))), 0));
        let mut renderer = Renderer::new(&tree, id(0));
        let mut consumer = load(&tree, &renderer);
        for (value, label, expected) in [
            (
                Some("Moved to position 2 of 8"),
                Some("Status"),
                Some("Moved to position 2 of 8"),
            ),
            (
                Some("Moved to position 3 of 8"),
                Some("Status"),
                Some("Moved to position 3 of 8"),
            ),
            (Some("Moved to position 3 of 8"), Some("Renamed"), None),
            (Some("Moved to position 3 of 8"), Some("Renamed"), None),
            (None, Some("Renamed"), None),
        ] {
            apply(
                &mut tree,
                &mut renderer,
                vec![Op::Patch {
                    id: id(65_536),
                    props: PropsPatch {
                        accessibility: Some(Box::new(Patch::Set(declaration(value, label)))),
                        ..Default::default()
                    },
                }],
            );
            let mut events = LiveAnnouncements::default();
            consumer.update_and_process_changes(
                update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0)),
                &mut events,
            );
            assert_eq!(
                events.0,
                expected.into_iter().map(str::to_owned).collect::<Vec<_>>()
            );
            assert_eq!(node(&consumer, 65_536).value().as_deref(), value);
        }
    }
}

#[test]
fn live_regions_respect_hidden_and_explicitly_transparent_declarations() {
    let live = Accessibility {
        live: Some(AccessibilityLive::Polite),
        value: text("Announcement").map(tansy_core::AccessibilityValue::text),
        ..Default::default()
    };
    let mut ops = Vec::new();
    for (offset, props) in [
        with(Accessibility {
            hidden: true,
            ..live.clone()
        }),
        Props {
            hidden: true,
            ..with(live.clone())
        },
        with(Accessibility {
            role: Some(AccessibilityRole::None),
            ..live.clone()
        }),
    ]
    .into_iter()
    .enumerate()
    {
        let parent =
            65_536 + u64::try_from(offset).unwrap_or_else(|_| unreachable!("three nodes")) * 2;
        ops.extend(create(parent, view(props), 0));
        ops.extend(create(parent + 1, view(with(live.clone())), parent));
    }
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    for hidden in [65_536, 65_537, 65_538, 65_539, 65_540] {
        assert!(published(&consumer, hidden).is_none());
    }
    // `role:none` flattens only itself, rather than hiding live descendants.
    assert_eq!(node(&consumer, 65_541).live(), accesskit::Live::Polite);
}

#[test]
fn added_live_values_announce_but_off_values_and_label_only_regions_do_not() {
    let mut tree = tree(Vec::new());
    let mut renderer = Renderer::new(&tree, id(0));
    let mut consumer = load(&tree, &renderer);
    let mut ops = Vec::new();
    for (offset, live, value) in [
        (0, Some(AccessibilityLive::Polite), Some("Polite result")),
        (1, Some(AccessibilityLive::Assertive), Some("Urgent result")),
        (2, None, Some("Silent result")),
        (3, Some(AccessibilityLive::Polite), None),
    ] {
        ops.extend(create(
            65_536 + offset,
            view(with(Accessibility {
                live,
                label: text("Status"),
                value: value
                    .and_then(text)
                    .map(tansy_core::AccessibilityValue::text),
                ..Default::default()
            })),
            0,
        ));
    }
    apply(&mut tree, &mut renderer, ops);
    let mut events = LiveAnnouncements::default();
    consumer.update_and_process_changes(
        update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0)),
        &mut events,
    );
    // Consumer change traversal does not promise sibling callback order.
    events.0.sort();
    assert_eq!(events.0, ["Polite result", "Urgent result"]);
    assert_eq!(node(&consumer, 65_538).live(), accesskit::Live::Off);
}

#[test]
fn absent_live_does_not_inherit_a_parent_announcement_priority() {
    let mut ops = create(
        65_536,
        view(with(Accessibility {
            live: Some(AccessibilityLive::Assertive),
            ..Default::default()
        })),
        0,
    );
    ops.extend(paragraph(
        65_537,
        65_538,
        Props::default(),
        "Ordinary text",
        65_536,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert_eq!(node(&consumer, 65_536).live(), accesskit::Live::Assertive);
    assert_eq!(node(&consumer, 65_537).live(), accesskit::Live::Off);
}
