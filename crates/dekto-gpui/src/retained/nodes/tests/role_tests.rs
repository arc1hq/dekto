use super::super::RoleControl;
use dekto_core::{AccessibilityRole, WireEnum};

/// The spellings of every declared role whose table entry satisfies `view`, in
/// declaration order.
fn roles_in(view: fn(RoleControl) -> bool) -> Vec<&'static str> {
    AccessibilityRole::SPELLINGS
        .iter()
        .copied()
        .filter(|spelling| {
            view(RoleControl::of(
                AccessibilityRole::from_wire(spelling).unwrap(),
            ))
        })
        .collect()
}

#[test]
fn the_two_views_differ_only_by_textbox() {
    assert_eq!(
        roles_in(RoleControl::owns_press),
        [
            "button",
            "link",
            "checkbox",
            "switch",
            "radio",
            "tab",
            "menuitem",
            "menuitemcheckbox",
            "menuitemradio",
            "combobox",
        ]
    );
    assert_eq!(
        roles_in(RoleControl::published),
        [
            "button",
            "link",
            "checkbox",
            "switch",
            "radio",
            "tab",
            "menuitem",
            "menuitemcheckbox",
            "menuitemradio",
            "textbox",
            "combobox",
        ]
    );
}
