//! Declared values are separate from names and never replace native control state.
use super::semantics_tests::{children, declared, load, node, paragraph, text, view, with};
use super::tests::{create, id, tree};
use super::*;
use crate::tests::fixtures::secure_input;
use dekto_core::{
    AccessibilityState, AccessibilityValue, Kind, Props, SliderProps, TextInputProps, WireEnum,
};

fn declaration(role: Option<AccessibilityRole>, value: Option<&str>) -> Accessibility {
    Accessibility {
        value: value.and_then(text).map(AccessibilityValue::text),
        ..declared(role, Some("Size"))
    }
}

#[test]
fn combobox_publishes_label_value_click_and_only_visible_children() {
    for press in [false, true] {
        for value in [Some("Medium"), None] {
            for hidden in [false, true] {
                let mut ops = create(
                    65_536,
                    view(Props {
                        press,
                        ..with(declaration(Some(AccessibilityRole::ComboBox), value))
                    }),
                    0,
                );
                ops.extend(paragraph(
                    65_537,
                    65_538,
                    with(Accessibility {
                        hidden,
                        ..Accessibility::default()
                    }),
                    "Medium",
                    65_536,
                ));
                let tree = tree(ops);
                let consumer = load(&tree, &Renderer::new(&tree, id(0)));
                let combo = node(&consumer, 65_536);
                assert_eq!(combo.role(), Role::ComboBox);
                assert_eq!(combo.label().as_deref(), Some("Size"));
                assert_eq!(combo.value().as_deref(), value);
                assert_eq!(
                    combo.data().supports_action(accesskit::Action::Click),
                    press
                );
                assert_eq!(
                    children(&consumer, 65_536),
                    if hidden { vec![] } else { vec![65_537] }
                );
            }
        }
    }
}

#[test]
fn declared_values_publish_on_non_native_value_roles() {
    for role in [
        AccessibilityRole::Button,
        AccessibilityRole::Image,
        AccessibilityRole::Header,
        AccessibilityRole::TextBox,
        AccessibilityRole::ComboBox,
    ] {
        let tree = tree(create(
            65_536,
            view(with(declaration(Some(role), Some("Medium")))),
            0,
        ));
        let consumer = load(&tree, &Renderer::new(&tree, id(0)));
        assert_eq!(node(&consumer, 65_536).value().as_deref(), Some("Medium"));
    }
}

#[test]
fn labels_fields_and_sliders_keep_their_own_values_even_with_a_different_role() {
    for role in [None, Some(AccessibilityRole::ComboBox)] {
        let mut ops = paragraph(
            65_536,
            65_537,
            with(Accessibility {
                value: text("Ignored").map(AccessibilityValue::text),
                ..Accessibility::default()
            }),
            "Visible",
            0,
        );
        ops.extend(create(
            65_538,
            Kind::TextInput(Box::new(TextInputProps {
                props: with(declaration(role, Some("Ignored"))),
                default_value: "Live".into(),
                ..TextInputProps::default()
            })),
            0,
        ));
        ops.extend(create(
            65_539,
            Kind::Slider(Box::new(SliderProps {
                props: with(declaration(role, Some("Ignored"))),
                default_value: Some(0.5),
                ..SliderProps::default()
            })),
            0,
        ));
        // A View declared text is Label-role too, and keeps its label as its value.
        ops.extend(create(
            65_540,
            view(with(declaration(
                Some(AccessibilityRole::Text),
                Some("Ignored"),
            ))),
            0,
        ));
        let tree = tree(ops);
        let consumer = load(&tree, &Renderer::new(&tree, id(0)));
        assert_eq!(node(&consumer, 65_536).value().as_deref(), Some("Visible"));
        assert_eq!(node(&consumer, 65_538).value().as_deref(), Some("Live"));
        assert_eq!(node(&consumer, 65_539).value(), None);
        assert_eq!(node(&consumer, 65_539).numeric_value(), Some(0.5));
        assert_eq!(node(&consumer, 65_540).value().as_deref(), Some("Size"));
    }
}

#[test]
fn heading_summary_excludes_nested_combobox_label_and_content() {
    let mut ops = create(
        65_536,
        view(with(declared(Some(AccessibilityRole::Header), None))),
        0,
    );
    ops.extend(paragraph(65_537, 65_538, Props::default(), "Title", 65_536));
    ops.extend(create(
        65_539,
        view(with(declaration(
            Some(AccessibilityRole::ComboBox),
            Some("Medium"),
        ))),
        65_536,
    ));
    ops.extend(paragraph(
        65_540,
        65_541,
        Props::default(),
        "Leaked",
        65_539,
    ));
    let tree = tree(ops);
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert_eq!(node(&consumer, 65_536).label().as_deref(), Some("Title"));
    assert_eq!(node(&consumer, 65_539).value().as_deref(), Some("Medium"));
}

#[test]
fn numeric_publication_and_native_precedence() -> Result<(), dekto_core::AccessibilityValueError> {
    for role in [
        AccessibilityRole::ProgressBar,
        AccessibilityRole::ComboBox,
        AccessibilityRole::Text,
    ] {
        let declaration = Accessibility {
            role: Some(role),
            value: AccessibilityValue::new(text("Summary"), Some(0.4), Some(0.0), Some(1.0))?,
            ..declared(Some(role), Some("Name"))
        };
        let mut ops = create(65_536, view(with(declaration.clone())), 0);
        ops.extend(create(
            65_537,
            Kind::TextInput(Box::new(TextInputProps {
                props: with(declaration.clone()),
                default_value: "Live".into(),
                ..TextInputProps::default()
            })),
            0,
        ));
        ops.extend(create(
            65_538,
            Kind::Slider(Box::new(SliderProps {
                props: with(declaration),
                default_value: Some(0.7),
                ..SliderProps::default()
            })),
            0,
        ));
        let tree = tree(ops);
        let consumer = load(&tree, &Renderer::new(&tree, id(0)));
        let progress = node(&consumer, 65_536);
        if role == AccessibilityRole::Text {
            assert_eq!(progress.value().as_deref(), Some("Name"));
            assert_eq!(progress.numeric_value(), None);
        } else {
            assert_eq!(progress.numeric_value(), Some(0.4));
            assert_eq!(progress.min_numeric_value(), Some(0.0));
            assert_eq!(progress.max_numeric_value(), Some(1.0));
            assert_eq!(
                progress.value().as_deref(),
                if role == AccessibilityRole::ProgressBar {
                    None
                } else {
                    Some("Summary")
                }
            );
        }
        if role == AccessibilityRole::ProgressBar {
            assert_eq!(progress.role(), Role::ProgressIndicator);
            for action in [
                accesskit::Action::Click,
                accesskit::Action::Focus,
                accesskit::Action::SetValue,
                accesskit::Action::Increment,
                accesskit::Action::Decrement,
            ] {
                assert!(!progress.data().supports_action(action));
            }
        }
        let input = node(&consumer, 65_537);
        assert_eq!(
            input.value().as_deref(),
            Some(if role == AccessibilityRole::Text {
                "Name"
            } else {
                "Live"
            })
        );
        assert_eq!(input.numeric_value(), None);
        let slider = node(&consumer, 65_538);
        assert_eq!(slider.numeric_value(), Some(0.7));
        assert_eq!(slider.min_numeric_value(), Some(0.0));
        assert_eq!(slider.max_numeric_value(), Some(1.0));
    }
    Ok(())
}

/// Every declared role, and none.
fn roles() -> impl Iterator<Item = Option<AccessibilityRole>> {
    std::iter::once(None).chain(
        AccessibilityRole::SPELLINGS
            .iter()
            .map(|spelling| Some(AccessibilityRole::from_wire(spelling).expect("a spelling"))),
    )
}

/// Any other role would lose macOS's `AXSecureTextField`, and `none` the node itself
/// (PWD-1). The value is the empty string `NSSecureTextField` reports, not an absent one.
#[test]
fn a_secure_input_is_an_empty_secure_field_whatever_it_declares() {
    for role in roles() {
        for label in [None, Some("API key")] {
            let mut ops = create(65_536, view(Props::default()), 0);
            let declaration = Accessibility {
                label: label.and_then(text),
                hint: text("From your account page"),
                live: Some(AccessibilityLive::Assertive),
                state: AccessibilityState {
                    checked: Some(Checked::True),
                    ..AccessibilityState::default()
                },
                ..declaration(role, Some("Declared"))
            };
            ops.extend(create(
                65_537,
                secure_input("hunter2", with(declaration)),
                65_536,
            ));
            let tree = tree(ops);
            let consumer = load(&tree, &Renderer::new(&tree, id(0)));
            let field = node(&consumer, 65_537);
            assert_eq!(field.role(), Role::PasswordInput, "{role:?}");
            assert_eq!(field.value().as_deref(), Some(""), "{role:?}");
            assert_eq!(field.label().as_deref(), label, "{role:?}");
            assert_eq!(
                field.description().as_deref(),
                Some("From your account page")
            );
            assert_eq!(field.placeholder(), Some("Paste it here"), "{role:?}");
            // macOS answers a toggle state or a number in place of the value.
            assert_eq!(field.toggled(), None, "{role:?}");
            assert_eq!(field.numeric_value(), None, "{role:?}");
            // A character count, a selection or a range needs text runs to read.
            assert!(!field.supports_text_ranges(), "{role:?}");
            assert_eq!(field.raw_text_selection(), None, "{role:?}");
            assert_eq!(field.children().count(), 0, "{role:?}");
        }
    }
    // Accessibility-hidden still hides it, as any node.
    let hidden = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    let tree = tree(create(65_537, secure_input("hunter2", with(hidden)), 0));
    let consumer = load(&tree, &Renderer::new(&tree, id(0)));
    assert!(crate::tests::support::published(&consumer, 65_537).is_none());
}

/// A container named from its content is named without the secure input in it, whether
/// Dekto derives the name (a Switch, a header) or `AccessKit` does (the rest, from
/// descendants published as a `Label`), and whatever role the input declares.
#[test]
fn a_container_is_named_without_the_secure_input_in_it() {
    for container in [
        AccessibilityRole::Switch,
        AccessibilityRole::Header,
        AccessibilityRole::Button,
        AccessibilityRole::CheckBox,
        AccessibilityRole::Link,
        AccessibilityRole::MenuItem,
        AccessibilityRole::MenuItemCheckBox,
        AccessibilityRole::MenuItemRadio,
        AccessibilityRole::Radio,
    ] {
        for role in roles() {
            let mut ops = create(65_536, view(with(declared(Some(container), None))), 0);
            ops.extend(paragraph(
                65_537,
                65_538,
                Props::default(),
                "Use a key",
                65_536,
            ));
            ops.extend(create(
                65_539,
                secure_input("hunter2", with(declared(role, None))),
                65_536,
            ));
            // With nothing but the input, the tooltip is the name, as for an icon.
            let icon = Accessibility {
                tooltip: text("Key"),
                ..declared(Some(container), None)
            };
            ops.extend(create(65_540, view(with(icon)), 0));
            ops.extend(create(
                65_541,
                secure_input("hunter2", with(declared(role, None))),
                65_540,
            ));
            let tree = tree(ops);
            let consumer = load(&tree, &Renderer::new(&tree, id(0)));
            let context = format!("{container:?} around {role:?}");
            let named = node(&consumer, 65_536);
            assert_eq!(named.label().as_deref(), Some("Use a key"), "{context}");
            let icon = node(&consumer, 65_540);
            assert_eq!(icon.label().as_deref(), Some("Key"), "{context}");
        }
    }
}
