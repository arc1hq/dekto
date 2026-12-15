use super::super::tests::{create, id, tree};
use super::*;
use crate::tests::fixtures::secure_input;
use dekto_core::{AccessibilityRole, AccessibilityText, Kind, Props, TextInputProps};

fn labelled(label: &str) -> Props {
    Props {
        accessibility: Some(Box::new(Accessibility {
            label: AccessibilityText::new(label.into()).expect("test label"),
            ..Accessibility::default()
        })),
        ..Props::default()
    }
}

fn summarized(tree: &Tree) -> String {
    let root = tree.get(id(65_536)).expect("test row");
    let result = summary(tree, root, Scope::Subtree);
    let folded = result
        .chars()
        .flat_map(char::to_lowercase)
        .collect::<String>();
    let mut search = PrefixSearch::new();
    for boundary in folded
        .char_indices()
        .map(|(index, _)| index)
        .chain([folded.len()])
    {
        let prefix = folded.get(..boundary).expect("char boundary");
        assert!(search.matches(tree, root, prefix), "prefix {prefix:?}");
        assert!(!search.matches(tree, root, &format!("{prefix}\0")));
    }
    result
}

#[test]
fn summary_prefixes_cross_lowercase_expansions_and_paragraph_separators() {
    let mut ops = create(65_536, Kind::View(Props::default()), 0);
    ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_538, Kind::Raw("İSTANBUL".into()), 65_537));
    ops.extend(create(65_539, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_540, Kind::Raw("Über".into()), 65_539));
    assert_eq!(summarized(&tree(ops)), "İSTANBUL Über");
}

#[test]
fn summaries_join_paragraphs_keep_spans_and_skip_hidden_subtrees() {
    let mut ops = create(65_536, Kind::View(Props::default()), 0);
    // "Hello, world" across an inline span, then a second paragraph.
    ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_538, Kind::Raw("Hello, ".into()), 65_537));
    ops.extend(create(65_539, Kind::Text(Props::default()), 65_537));
    ops.extend(create(65_540, Kind::Raw("world".into()), 65_539));
    ops.extend(create(65_541, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_542, Kind::Raw("Second".into()), 65_541));
    // Display-hidden and accessibility-hidden paragraphs are not read.
    let hidden = Props {
        hidden: true,
        ..Props::default()
    };
    ops.extend(create(65_543, Kind::Text(hidden), 65_536));
    ops.extend(create(65_544, Kind::Raw("Gone".into()), 65_543));
    let mut silent = labelled("Never");
    if let Some(declaration) = silent.accessibility.as_deref_mut() {
        declaration.hidden = true;
    }
    ops.extend(create(65_545, Kind::Text(silent), 65_536));
    ops.extend(create(65_546, Kind::Raw("Silent".into()), 65_545));
    // A labelled descendant is read by its label, not its text.
    ops.extend(create(65_547, Kind::View(labelled("Avatar")), 65_536));
    ops.extend(create(65_548, Kind::Text(Props::default()), 65_547));
    ops.extend(create(65_549, Kind::Raw("Not read".into()), 65_548));
    // A field contributes its live value.
    let field = TextInputProps {
        default_value: "draft".into(),
        ..TextInputProps::default()
    };
    ops.extend(create(65_550, Kind::TextInput(Box::new(field)), 65_536));
    ops.extend(create(65_551, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_552, Kind::Raw(String::new()), 65_551));
    ops.extend(create(65_553, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_554, Kind::Raw("End".into()), 65_553));
    assert_eq!(
        summarized(&tree(ops)),
        "Hello, world Second Avatar draft End"
    );
}

#[test]
fn content_summaries_skip_controls_by_published_role_and_read_everything_else() {
    let role = |role: Option<AccessibilityRole>, press: bool, focusable: bool| Props {
        press,
        focusable: focusable.into(),
        accessibility: role.map(|role| {
            Box::new(Accessibility {
                role: Some(role),
                ..Accessibility::default()
            })
        }),
        ..Props::default()
    };
    let mut ops = create(65_536, Kind::View(Props::default()), 0);
    let mut next = 65_537;
    for (props, text) in [
        // Controls: an undeclared press or focus target, and declared controls.
        (role(None, true, false), "pressed"),
        (role(None, false, true), "focused"),
        (
            role(Some(AccessibilityRole::CheckBox), false, false),
            "checked",
        ),
        (
            role(Some(AccessibilityRole::MenuItem), false, false),
            "menu",
        ),
        (
            role(Some(AccessibilityRole::MenuItemCheckBox), false, false),
            "wrap",
        ),
        (
            role(Some(AccessibilityRole::MenuItemRadio), false, false),
            "small",
        ),
        (
            role(Some(AccessibilityRole::ComboBox), false, false),
            "choice",
        ),
        // Content: a declared role that is not a control wins over press and
        // focus, and `none` publishes nothing of its own, so its text is content.
        (role(Some(AccessibilityRole::None), true, true), "Plain"),
        (role(Some(AccessibilityRole::Text), true, false), "Caption"),
        (
            role(Some(AccessibilityRole::Toolbar), false, false),
            "Tools",
        ),
    ] {
        ops.extend(create(next, Kind::View(props), 65_536));
        ops.extend(create(next + 1, Kind::Text(Props::default()), next));
        ops.extend(create(next + 2, Kind::Raw(text.into()), next + 1));
        next += 3;
    }
    let slider = dekto_core::SliderProps {
        max: 10.0,
        default_value: Some(3.0),
        ..dekto_core::SliderProps::default()
    };
    ops.extend(create(next, Kind::Slider(Box::new(slider)), 65_536));
    let tree = tree(ops);
    let root = tree.get(id(65_536)).expect("test row");
    assert_eq!(summary(&tree, root, Scope::Content), "Plain Caption Tools");
    assert_eq!(
        summary(&tree, root, Scope::Subtree),
        "pressed focused checked menu wrap small choice Plain Caption Tools"
    );
}

#[test]
fn summaries_stop_at_the_byte_cap_on_a_character_boundary() {
    let mut ops = create(65_536, Kind::View(Props::default()), 0);
    ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
    // One ASCII byte, then two-byte characters: the cap falls inside one.
    let long = format!("a{}", "é".repeat(MAX_ACCESSIBILITY_TEXT_BYTES));
    ops.extend(create(65_538, Kind::Raw(long), 65_537));
    ops.extend(create(65_539, Kind::Text(Props::default()), 65_536));
    ops.extend(create(65_540, Kind::Raw("after".into()), 65_539));
    let summary = summarized(&tree(ops));
    assert_eq!(summary.len(), MAX_ACCESSIBILITY_TEXT_BYTES - 1);
    assert!(summary.ends_with('é'));
}

#[test]
fn summaries_visit_a_bounded_number_of_nodes() {
    let mut ops = create(65_536, Kind::View(Props::default()), 0);
    for paragraph in 0..1_000 {
        let text = 65_537 + paragraph * 2;
        ops.extend(create(text, Kind::Text(Props::default()), 65_536));
        ops.extend(create(text + 1, Kind::Raw("x".into()), text));
    }
    // The row, then one paragraph and its raw text per word.
    let words = (MAX_SUMMARY_NODES - 1) / 2;
    assert_eq!(summarized(&tree(ops)), vec!["x"; words].join(" "));
}

/// A secure input, labelled or not, is in neither scope's summary, and no prefix of its
/// text matches, so menu type-ahead cannot be used to guess it.
#[test]
fn summaries_and_prefixes_leave_out_a_secure_inputs_text() {
    for props in [Props::default(), labelled("API key")] {
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_538, Kind::Raw("Before".into()), 65_537));
        ops.extend(create(65_539, secure_input("hunter2", props), 65_536));
        ops.extend(create(65_540, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_541, Kind::Raw("After".into()), 65_540));
        let tree = tree(ops);
        assert_eq!(summarized(&tree), "Before After");
        let field = tree.get(id(65_539)).expect("the input");
        for scope in [Scope::Subtree, Scope::Content] {
            assert_eq!(summary(&tree, field, scope), "");
        }
        assert!(!PrefixSearch::new().matches(&tree, field, "h"));
    }
}
