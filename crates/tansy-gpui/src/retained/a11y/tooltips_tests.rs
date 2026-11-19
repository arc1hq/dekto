//! Declared tooltips in the snapshot: the name of a node that has none, otherwise its
//! description, checked through the consumer AccessKit runs. The macOS adapter reads
//! the consumer's name as `AXTitle` and its description as `AXHelp`.
use super::semantics_tests::{apply, image, load, node, paragraph, text, view, with};
use super::tests::{create, id, tree};
use super::*;
use crate::tests::support::published;
use tansy_core::{Kind, Op, Patch, PropsPatch, TextInputProps};

/// A declaration with `tooltip` and, where given, a role, label and hint.
fn tip(
    role: Option<AccessibilityRole>,
    label: Option<&str>,
    hint: Option<&str>,
    tooltip: &str,
) -> Accessibility {
    Accessibility {
        role,
        label: label.and_then(text),
        hint: hint.and_then(text),
        tooltip: text(tooltip),
        ..Accessibility::default()
    }
}

/// A pressable View declared `button`, as JS `Pressable` emits it.
fn pressable(declaration: Accessibility) -> Kind {
    view(Props {
        press: true,
        ..with(declaration)
    })
}

const BUTTON: Option<AccessibilityRole> = Some(AccessibilityRole::Button);

/// What the consumer reads: (role, name, value, description).
type Reading<'a> = (Role, Option<&'a str>, Option<&'a str>, Option<&'a str>);

/// Asserts what the consumer reads for each `(node, reading)`.
fn expect(consumer: &accesskit_consumer::Tree, expected: &[(u64, Reading<'_>)]) {
    for &(value, (role, name, text, description)) in expected {
        let published = node(consumer, value);
        assert_eq!(
            (
                published.role(),
                published.label().as_deref(),
                published.value().as_deref(),
                published.description().as_deref(),
            ),
            (role, name, text, description),
            "{value}"
        );
    }
}

/// Asserts the name and description a fresh snapshot publishes for node 65 536.
fn named(tree: &Tree, renderer: &Renderer, name: Option<&str>, description: Option<&str>) {
    let consumer = load(tree, renderer);
    let published = node(&consumer, 65_536);
    assert_eq!(
        (
            published.label().as_deref(),
            published.description().as_deref()
        ),
        (name, description)
    );
}

#[test]
fn a_tooltip_names_a_node_without_a_name_and_otherwise_describes_it() {
    // An icon-only button: its picture has no label, so it has no content.
    let mut ops = create(65_536, pressable(tip(BUTTON, None, None, "Bold (⌘B)")), 0);
    ops.extend(create(65_537, image(Props::default()), 65_536));
    // A labelled button.
    ops.extend(create(
        65_538,
        pressable(tip(BUTTON, Some("Save"), None, "Save the document")),
        0,
    ));
    // A declared hint wins over the tooltip, with a label and without one.
    ops.extend(create(
        65_539,
        pressable(tip(BUTTON, Some("Save"), Some("Saves it"), "Save (⌘S)")),
        0,
    ));
    ops.extend(create(
        65_540,
        pressable(tip(BUTTON, None, Some("Makes it bold"), "Bold (⌘B)")),
        0,
    ));
    // A Text keeps its visible text as its value.
    ops.extend(paragraph(
        65_541,
        65_542,
        with(tip(None, None, None, "Last saved 10:42")),
        "Saved",
        0,
    ));
    // A button with text content is named by it through the consumer.
    ops.extend(create(
        65_543,
        pressable(tip(BUTTON, None, None, "Save (⌘S)")),
        0,
    ));
    ops.extend(paragraph(65_544, 65_545, Props::default(), "Save", 65_543));
    // Content inside a nested control does not title the outer button.
    ops.extend(create(
        65_546,
        pressable(tip(BUTTON, None, None, "Tools")),
        0,
    ));
    ops.extend(create(
        65_547,
        pressable(tip(BUTTON, Some("Inner"), None, "Inner tip")),
        65_546,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    let button = Role::Button;
    expect(
        &consumer,
        &[
            (65_536, (button, Some("Bold (⌘B)"), None, None)),
            (
                65_538,
                (button, Some("Save"), None, Some("Save the document")),
            ),
            (65_539, (button, Some("Save"), None, Some("Saves it"))),
            (
                65_540,
                (button, Some("Bold (⌘B)"), None, Some("Makes it bold")),
            ),
            (
                65_541,
                (Role::Label, None, Some("Saved"), Some("Last saved 10:42")),
            ),
            (65_543, (button, Some("Save"), None, Some("Save (⌘S)"))),
            (65_546, (button, Some("Tools"), None, None)),
            (65_547, (button, Some("Inner"), None, Some("Inner tip"))),
        ],
    );
    // The button with text publishes no name of its own: the consumer derives it, as
    // it does for a button without a tooltip.
    let snapshot = Snapshot::build(&tree, &Renderer::new(&tree, id(0)), Bounds::default(), 1.0);
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.id == id(65_543))
        .expect("the button is published");
    assert_eq!(entry.node.label(), None);
    // No published node carries AccessKit's `tooltip` property, which macOS ignores.
    assert!(
        snapshot
            .entries
            .iter()
            .all(|entry| entry.node.tooltip().is_none())
    );
}

#[test]
fn fields_pictures_views_and_headers_follow_the_same_rule() {
    // A field's value is not its name.
    let field = TextInputProps {
        props: with(tip(None, None, None, "Search")),
        default_value: "draft".into(),
        ..TextInputProps::default()
    };
    let mut ops = create(65_548, Kind::TextInput(Box::new(field)), 0);
    // A picture or a plain View with only a tooltip is published, not dropped.
    ops.extend(create(
        65_549,
        image(with(tip(None, None, None, "Company logo"))),
        0,
    ));
    ops.extend(create(
        65_550,
        view(with(tip(None, None, None, "Empty"))),
        0,
    ));
    ops.extend(create(
        65_551,
        view(with(tip(None, None, None, "Totals for May"))),
        0,
    ));
    ops.extend(paragraph(65_552, 65_553, Props::default(), "42", 65_551));
    // A header is named by its content, or by its tooltip when it has none.
    let header = Some(AccessibilityRole::Header);
    ops.extend(create(
        65_554,
        view(with(tip(header, None, None, "Inbox"))),
        0,
    ));
    ops.extend(create(
        65_555,
        view(with(tip(header, None, None, "Intro"))),
        0,
    ));
    ops.extend(paragraph(65_556, 65_557, Props::default(), "Title", 65_555));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    expect(
        &consumer,
        &[
            (
                65_548,
                (Role::TextInput, Some("Search"), Some("draft"), None),
            ),
            (65_549, (Role::Image, Some("Company logo"), None, None)),
            (65_550, (Role::Group, Some("Empty"), None, None)),
            (65_551, (Role::Group, None, None, Some("Totals for May"))),
            (65_554, (Role::Heading, Some("Inbox"), None, None)),
            (65_555, (Role::Heading, Some("Title"), None, Some("Intro"))),
        ],
    );
}

#[test]
fn an_accessibility_hidden_node_publishes_its_tooltip_nowhere_and_no_bubble_is_published() {
    let hidden = Accessibility {
        hidden: true,
        ..tip(BUTTON, None, None, "Secret")
    };
    let mut ops = create(65_536, pressable(hidden), 0);
    // A hidden ancestor removes a described descendant with it.
    let ancestor = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    ops.extend(create(65_537, view(with(ancestor)), 0));
    ops.extend(create(
        65_538,
        pressable(tip(BUTTON, None, None, "Also secret")),
        65_537,
    ));
    ops.extend(create(
        65_539,
        pressable(tip(BUTTON, None, None, "Shown")),
        0,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert!(published(&consumer, 65_536).is_none());
    assert!(published(&consumer, 65_538).is_none());
    assert_eq!(node(&consumer, 65_539).label().as_deref(), Some("Shown"));
    let update = super::tests::update(Snapshot::build(
        &tree,
        &Renderer::new(&tree, id(0)),
        Bounds::default(),
        1.0,
    ));
    // Window, host and the one visible button: the tooltip is on the node itself.
    assert_eq!(update.nodes.len(), 3);
    for (_, published) in &update.nodes {
        assert_ne!(published.role(), Role::Tooltip);
        for text in [published.label(), published.description()] {
            assert!(!text.is_some_and(|text| text.contains("ecret")));
        }
    }
}

#[test]
fn a_tooltip_patch_republishes_the_name_and_description() {
    let mut tree = tree(create(65_536, pressable(tip(BUTTON, None, None, "One")), 0));
    let mut renderer = Renderer::new(&tree, id(0));
    let set = |declaration: Accessibility| {
        vec![Op::Patch {
            id: id(65_536),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(declaration))),
                ..PropsPatch::default()
            },
        }]
    };
    named(&tree, &renderer, Some("One"), None);
    apply(
        &mut tree,
        &mut renderer,
        set(tip(BUTTON, None, None, "Two")),
    );
    named(&tree, &renderer, Some("Two"), None);
    apply(
        &mut tree,
        &mut renderer,
        set(tip(BUTTON, Some("Name"), None, "Two")),
    );
    named(&tree, &renderer, Some("Name"), Some("Two"));
    // Without a tooltip the button is unnamed again, as before tooltips existed.
    apply(
        &mut tree,
        &mut renderer,
        set(Accessibility {
            role: BUTTON,
            ..Accessibility::default()
        }),
    );
    named(&tree, &renderer, None, None);
    // Content that arrives later takes the name over and leaves the description.
    apply(
        &mut tree,
        &mut renderer,
        set(tip(BUTTON, None, None, "Two")),
    );
    apply(
        &mut tree,
        &mut renderer,
        paragraph(65_537, 65_538, Props::default(), "Save", 65_536),
    );
    named(&tree, &renderer, Some("Save"), Some("Two"));
}

#[test]
fn whether_a_tooltip_names_its_node_is_decided_once_per_tree_revision() {
    let mut ops = create(65_536, pressable(tip(BUTTON, None, None, "Save (⌘S)")), 0);
    ops.extend(paragraph(65_537, 65_538, Props::default(), "Save", 65_536));
    let mut tree = tree(ops);
    let mut renderer = Renderer::new(&tree, id(0));
    named(&tree, &renderer, Some("Save"), Some("Save (⌘S)"));
    // Empty the cached summary behind the cache's back: a later build at the same
    // revision names the button by its tooltip, so it read the cache, not the subtree.
    let mut contents = renderer.a11y_cache.contents.take();
    assert_eq!(contents.revision, Some(tree.revision()));
    assert_eq!(contents.names.len(), 1);
    contents.names.insert(id(65_536), "".into());
    renderer.a11y_cache.contents.set(contents);
    named(&tree, &renderer, Some("Save (⌘S)"), None);
    // Any accepted batch re-reads the subtree.
    apply(&mut tree, &mut renderer, Vec::new());
    named(&tree, &renderer, Some("Save"), Some("Save (⌘S)"));
    // Nodes a tooltip cannot name never pay for a summary: a Text, a labelled
    // button, a button without a tooltip and a field.
    let mut ops = paragraph(
        65_536,
        65_537,
        with(tip(None, None, None, "Hint")),
        "Text",
        0,
    );
    ops.extend(create(
        65_538,
        pressable(tip(BUTTON, Some("Labelled"), None, "Tip")),
        0,
    ));
    ops.extend(paragraph(65_539, 65_540, Props::default(), "Body", 65_538));
    ops.extend(create(65_541, pressable(Accessibility::default()), 0));
    ops.extend(paragraph(65_542, 65_543, Props::default(), "Plain", 65_541));
    let field = TextInputProps {
        props: with(tip(None, None, None, "Search")),
        ..TextInputProps::default()
    };
    ops.extend(create(65_544, Kind::TextInput(Box::new(field)), 0));
    let tree = super::tests::tree(ops);
    let renderer = Renderer::new(&tree, id(0));
    let consumer = load(&tree, &renderer);
    assert_eq!(node(&consumer, 65_544).label().as_deref(), Some("Search"));
    assert!(renderer.a11y_cache.contents.take().names.is_empty());
}
