//! `StatusItems::validate` on Rust-built declarations: every bound at the limit and one
//! past it, each reason, and the check order when two reasons compete.
use super::*;

fn token(value: u64) -> MenuItemToken {
    MenuItemToken::new(value).unwrap()
}

fn command(value: u64, label: &str) -> StatusMenuItem {
    StatusMenuItem::Command {
        item: token(value),
        label: label.into(),
        checked: false,
        disabled: false,
        activates: false,
    }
}

fn titled(title: &str) -> StatusItem {
    StatusItem {
        icon: None,
        title: Some(title.into()),
        tooltip: None,
        label: None,
        menu: Vec::new(),
    }
}

fn symbol(name: &str) -> StatusItem {
    StatusItem {
        icon: Some(StatusIcon::Symbol {
            symbol: name.into(),
        }),
        ..titled("x")
    }
}

fn with_menu(menu: Vec<StatusMenuItem>) -> StatusItem {
    StatusItem {
        menu,
        ..titled("x")
    }
}

fn validate(items: Vec<StatusItem>) -> Result<(), StatusItemsError> {
    StatusItems { items }.validate()
}

/// `depth` levels of submenus around one command: depth 1 is the command alone.
fn nested(depth: usize) -> StatusMenuItem {
    let mut entry = command(1, "x");
    for _ in 1..depth {
        entry = StatusMenuItem::Submenu {
            label: "sub".into(),
            items: vec![entry],
        };
    }
    entry
}

#[test]
fn item_count_bound() {
    assert_eq!(validate(Vec::new()), Ok(()));
    assert_eq!(validate(vec![titled("x"); MAX_STATUS_ITEMS]), Ok(()));
    assert_eq!(
        validate(vec![titled("x"); MAX_STATUS_ITEMS + 1]),
        Err(StatusItemsError::Count)
    );
}

#[test]
fn an_item_needs_an_icon_or_a_title() {
    let empty = StatusItem {
        title: None,
        ..titled("x")
    };
    assert_eq!(
        validate(vec![empty.clone()]),
        Err(StatusItemsError::Content)
    );
    let described = StatusItem {
        tooltip: Some("tip".into()),
        label: Some("Sync".into()),
        menu: vec![command(1, "x")],
        ..empty.clone()
    };
    assert_eq!(validate(vec![described]), Err(StatusItemsError::Content));
    let icon_only = StatusItem {
        icon: Some(StatusIcon::Symbol {
            symbol: "cloud.fill".into(),
        }),
        ..empty
    };
    assert_eq!(validate(vec![icon_only]), Ok(()));
    assert_eq!(validate(vec![titled("3")]), Ok(()));
}

/// Builds an item around one text field's value.
type WithText = fn(String) -> StatusItem;

#[test]
fn title_tooltip_and_label_bounds() {
    let cases: [(usize, WithText); 3] = [
        (MAX_STATUS_TITLE_BYTES, |text| StatusItem {
            title: Some(text),
            ..symbol("a")
        }),
        (MAX_STATUS_TEXT_BYTES, |text| StatusItem {
            tooltip: Some(text),
            ..titled("x")
        }),
        (MAX_STATUS_TEXT_BYTES, |text| StatusItem {
            label: Some(text),
            ..titled("x")
        }),
    ];
    for (limit, build) in cases {
        assert_eq!(validate(vec![build("x".repeat(limit))]), Ok(()));
        assert_eq!(
            validate(vec![build("é".repeat(limit / 2))]),
            Ok(()),
            "multibyte at the limit"
        );
        for refused in [
            "x".repeat(limit + 1),
            format!("{}é", "x".repeat(limit - 1)),
            String::new(),
        ] {
            assert_eq!(
                validate(vec![build(refused.clone())]),
                Err(StatusItemsError::Text),
                "{refused:?}"
            );
        }
        for control in (0..=31).chain(127..=159) {
            let text = format!("x{}", char::from_u32(control).unwrap());
            assert_eq!(validate(vec![build(text)]), Err(StatusItemsError::Text));
        }
    }
}

#[test]
fn symbol_grammar() {
    for accepted in [
        "a",
        "cloud.fill",
        "arrow.triangle.2.circlepath",
        "0",
        &"a".repeat(MAX_STATUS_SYMBOL_BYTES),
    ] {
        assert_eq!(validate(vec![symbol(accepted)]), Ok(()), "{accepted}");
    }
    for refused in [
        "",
        ".cloud",
        "cloud.",
        "cloud..fill",
        ".",
        "Cloud",
        "cloud fill",
        "cloud-fill",
        "cloud_fill",
        "../cloud",
        "cloud/fill",
        "clóud",
        "cloud\n",
        &"a".repeat(MAX_STATUS_SYMBOL_BYTES + 1),
    ] {
        assert_eq!(
            validate(vec![symbol(refused)]),
            Err(StatusItemsError::Symbol),
            "{refused:?}"
        );
    }
}

#[test]
fn bundle_path_bounds() {
    let bundle = |path: String| StatusItem {
        icon: Some(StatusIcon::Bundle {
            bundle: path,
            template: false,
        }),
        title: None,
        ..titled("x")
    };
    assert_eq!(validate(vec![bundle("icons/rec.png".into())]), Ok(()));
    assert_eq!(
        validate(vec![bundle("x".repeat(MAX_STATUS_ICON_PATH_BYTES))]),
        Ok(())
    );
    for refused in [
        String::new(),
        "x".repeat(MAX_STATUS_ICON_PATH_BYTES + 1),
        "icons/\u{7f}.png".into(),
        "icons/\n.png".into(),
    ] {
        assert_eq!(
            validate(vec![bundle(refused.clone())]),
            Err(StatusItemsError::Path),
            "{refused:?}"
        );
    }
}

#[test]
fn menu_entries_are_counted_over_every_item_and_level() {
    let separator = StatusMenuItem::Separator {
        separator: MenuSeparator,
    };
    let role = StatusMenuItem::Role {
        role: StatusRole::Quit,
    };
    // 3 items: 100 separators, 100 roles, and a submenu holding 55 commands: 256 entries.
    let submenu = |count: u64| StatusMenuItem::Submenu {
        label: "Recent".into(),
        items: (0..count).map(|value| command(value, "x")).collect(),
    };
    let declaration = |count| {
        vec![
            with_menu(vec![separator.clone(); 100]),
            with_menu(vec![role.clone(); 100]),
            with_menu(vec![submenu(count)]),
        ]
    };
    assert_eq!(validate(declaration(55)), Ok(()));
    assert_eq!(validate(declaration(56)), Err(StatusItemsError::Count));
}

#[test]
fn depth_bound() {
    assert_eq!(
        validate(vec![with_menu(vec![nested(MAX_MENU_DEPTH)])]),
        Ok(())
    );
    assert_eq!(
        validate(vec![with_menu(vec![nested(MAX_MENU_DEPTH + 1)])]),
        Err(StatusItemsError::Depth)
    );
    // Far deeper than the wire allows: the walk stops at the limit without recursing.
    assert_eq!(
        validate(vec![with_menu(vec![nested(1000)])]),
        Err(StatusItemsError::Depth)
    );
    // An empty submenu one level too deep is refused too: depth is checked per list.
    let mut empty = StatusMenuItem::Submenu {
        label: "sub".into(),
        items: Vec::new(),
    };
    for _ in 1..MAX_MENU_DEPTH {
        empty = StatusMenuItem::Submenu {
            label: "sub".into(),
            items: vec![empty],
        };
    }
    assert_eq!(
        validate(vec![with_menu(vec![empty])]),
        Err(StatusItemsError::Depth)
    );
}

#[test]
fn menu_labels_and_their_budget() {
    for (label, accepted) in [
        ("x".repeat(crate::MAX_MENU_LABEL_BYTES), true),
        ("x".repeat(crate::MAX_MENU_LABEL_BYTES + 1), false),
        (String::new(), false),
        ("a\tb".into(), false),
    ] {
        for entry in [
            command(1, &label),
            StatusMenuItem::Submenu {
                label: label.clone(),
                items: Vec::new(),
            },
        ] {
            assert_eq!(
                validate(vec![with_menu(vec![entry])]),
                if accepted {
                    Ok(())
                } else {
                    Err(StatusItemsError::Label)
                }
            );
        }
    }
    // 128 labels of 256 bytes fill the 32 KiB budget exactly, split over two items.
    let full = |first: u64| -> Vec<StatusMenuItem> {
        (first..first + 64)
            .map(|value| command(value, &"x".repeat(crate::MAX_MENU_LABEL_BYTES)))
            .collect()
    };
    let mut items = vec![with_menu(full(0)), with_menu(full(64))];
    assert_eq!(validate(items.clone()), Ok(()));
    items[1].menu.push(command(128, "x"));
    assert_eq!(validate(items), Err(StatusItemsError::LabelBudget));
}

#[test]
fn tokens_are_unique_over_the_whole_declaration() {
    assert_eq!(
        validate(vec![with_menu(vec![command(7, "a"), command(7, "b")])]),
        Err(StatusItemsError::DuplicateItem)
    );
    assert_eq!(
        validate(vec![
            with_menu(vec![command(7, "a")]),
            with_menu(vec![StatusMenuItem::Submenu {
                label: "sub".into(),
                items: vec![command(7, "b")],
            }]),
        ]),
        Err(StatusItemsError::DuplicateItem)
    );
    assert_eq!(
        validate(vec![with_menu(vec![command(7, "a"), command(8, "b")])]),
        Ok(())
    );
}

#[test]
fn check_order_when_reasons_compete() {
    let bad_symbol = StatusItem {
        title: Some(String::new()),
        ..symbol("Bad")
    };
    // The item count comes before every item's own checks.
    assert_eq!(
        validate(vec![bad_symbol.clone(); MAX_STATUS_ITEMS + 1]),
        Err(StatusItemsError::Count)
    );
    // Within an item: icon, then title, then tooltip, then label, then content.
    assert_eq!(validate(vec![bad_symbol]), Err(StatusItemsError::Symbol));
    let bad_title_and_tooltip = StatusItem {
        tooltip: Some(String::new()),
        ..titled("")
    };
    assert_eq!(
        validate(vec![bad_title_and_tooltip]),
        Err(StatusItemsError::Text)
    );
    let bad_label_and_content = StatusItem {
        label: Some("\n".into()),
        title: None,
        ..titled("x")
    };
    assert_eq!(
        validate(vec![bad_label_and_content]),
        Err(StatusItemsError::Text)
    );
    // An item's chrome comes before its menu.
    let bad_title_and_menu = StatusItem {
        menu: vec![command(1, "")],
        ..titled("")
    };
    assert_eq!(
        validate(vec![bad_title_and_menu]),
        Err(StatusItemsError::Text)
    );
    // Items in order: the first item's menu comes before the second item's chrome.
    assert_eq!(
        validate(vec![with_menu(vec![command(1, "")]), symbol("Bad")]),
        Err(StatusItemsError::Label)
    );
    // Depth-first in document order: a submenu's label and entries before its next
    // sibling.
    let menu = vec![
        StatusMenuItem::Submenu {
            label: "sub".into(),
            items: vec![command(1, "a"), command(1, "b")],
        },
        command(2, ""),
    ];
    assert_eq!(
        validate(vec![with_menu(menu)]),
        Err(StatusItemsError::DuplicateItem)
    );
    // A command's label before its token.
    assert_eq!(
        validate(vec![with_menu(vec![command(1, "a"), command(1, "")])]),
        Err(StatusItemsError::Label)
    );
    // A list's depth and count before its entries' labels.
    let mut too_deep_with_bad_label = command(1, "");
    for _ in 0..MAX_MENU_DEPTH {
        too_deep_with_bad_label = StatusMenuItem::Submenu {
            label: "sub".into(),
            items: vec![too_deep_with_bad_label],
        };
    }
    assert_eq!(
        validate(vec![with_menu(vec![too_deep_with_bad_label])]),
        Err(StatusItemsError::Depth)
    );
    let crowded = (0..=u64::try_from(MAX_STATUS_MENU_ITEMS).unwrap())
        .map(|value| command(value, ""))
        .collect();
    assert_eq!(
        validate(vec![with_menu(crowded)]),
        Err(StatusItemsError::Count)
    );
}

#[test]
fn reasons_display_their_wire_spelling() {
    assert_eq!(StatusItemsError::LabelBudget.to_string(), "label_budget");
    assert_eq!(
        StatusItemsError::DuplicateItem.to_string(),
        "duplicate_item"
    );
    assert_eq!(crate::WireEnum::as_wire(StatusRole::Open), "open");
}
