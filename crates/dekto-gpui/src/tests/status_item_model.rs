//! The status item model and its diff (TRAY-1), with no GPUI and no `AppKit`.
use crate::status_item::model::{
    Build, Chrome, Installed, Row, RowIndex, Selection, SessionState, SlotChange, SlotIndex,
    StatusModel, Tag,
};
use crate::stopped::STOPPED_TEXT;
use dekto_core::{
    MenuItemToken, MenuSeparator, StatusIcon, StatusItem, StatusItems, StatusMenuItem, StatusRole,
};

const APP: &str = "Notes";

fn token(value: u64) -> MenuItemToken {
    MenuItemToken::new(value).unwrap()
}

fn command(item: u64, label: &str) -> StatusMenuItem {
    StatusMenuItem::Command {
        item: token(item),
        label: label.to_owned(),
        checked: false,
        disabled: false,
        activates: false,
    }
}

fn separator() -> StatusMenuItem {
    StatusMenuItem::Separator {
        separator: MenuSeparator,
    }
}

fn titled(title: &str, menu: Vec<StatusMenuItem>) -> StatusItem {
    StatusItem {
        icon: None,
        title: Some(title.to_owned()),
        tooltip: None,
        label: None,
        menu,
    }
}

fn model(items: Vec<StatusItem>, state: SessionState) -> StatusModel {
    StatusModel::new(&StatusItems { items }, APP, state)
}

fn running(items: Vec<StatusItem>) -> StatusModel {
    model(items, SessionState::Running)
}

fn item(label: &str, checked: bool, row: Option<RowIndex>) -> Row {
    Row::Item {
        label: label.to_owned(),
        checked,
        row,
    }
}

/// The row index of the enabled item labelled `label`.
fn row_of(rows: &[Row], label: &str) -> RowIndex {
    rows.iter()
        .find_map(|row| match row {
            Row::Item {
                label: found,
                row: Some(index),
                ..
            } if found == label => Some(*index),
            _ => None,
        })
        .unwrap()
}

/// The rows of `count` successive choosable items, read back from their tags.
fn rows(count: u16) -> Vec<RowIndex> {
    (0..count)
        .map(|row| Tag::from_native(i64::from(row)).unwrap().row())
        .collect()
}

/// The tag of the item labelled `label` in installed slot `slot`.
fn tag_of(installed: &Installed, slot: usize, label: &str) -> Tag {
    let slot = installed.slot(SlotIndex(slot)).unwrap();
    slot.tag(row_of(slot.rows(), label))
}

fn select(item: u64) -> Selection {
    Selection::Command {
        item: token(item),
        activates: false,
    }
}

#[test]
fn a_declaration_becomes_flat_rows_and_a_dense_table_in_document_order() {
    let menu = vec![
        command(10, "Sync Now"),
        StatusMenuItem::Command {
            item: token(11),
            label: "Paused".to_owned(),
            checked: true,
            disabled: false,
            activates: false,
        },
        StatusMenuItem::Command {
            item: token(12),
            label: "Offline".to_owned(),
            checked: true,
            disabled: true,
            activates: false,
        },
        separator(),
        StatusMenuItem::Submenu {
            label: "Recent".to_owned(),
            items: vec![
                StatusMenuItem::Command {
                    item: token(13),
                    label: "Settings…".to_owned(),
                    checked: false,
                    disabled: false,
                    activates: true,
                },
                StatusMenuItem::Submenu {
                    label: "Empty".to_owned(),
                    items: vec![],
                },
                StatusMenuItem::Submenu {
                    label: "More".to_owned(),
                    items: vec![StatusMenuItem::Role {
                        role: StatusRole::Open,
                    }],
                },
            ],
        },
        StatusMenuItem::Role {
            role: StatusRole::Quit,
        },
    ];
    let model = running(vec![titled("3", menu)]);
    let [slot] = model.slots() else {
        panic!("one slot");
    };
    let row = rows(5);
    assert_eq!(
        slot.rows(),
        [
            item("Sync Now", false, Some(row[0])),
            item("Paused", true, Some(row[1])),
            item("Offline", true, None),
            Row::Separator,
            Row::SubmenuStart {
                label: "Recent".to_owned()
            },
            item("Settings…", false, Some(row[2])),
            Row::SubmenuStart {
                label: "Empty".to_owned()
            },
            Row::SubmenuEnd,
            Row::SubmenuStart {
                label: "More".to_owned()
            },
            item("Open Notes", false, Some(row[3])),
            Row::SubmenuEnd,
            Row::SubmenuEnd,
            item("Quit Notes", false, Some(row[4])),
        ]
    );
    assert_eq!(
        slot.selections(),
        [
            select(10),
            select(11),
            Selection::Command {
                item: token(13),
                activates: true,
            },
            Selection::Role(StatusRole::Open),
            Selection::Role(StatusRole::Quit),
        ]
    );
}

#[test]
fn an_item_without_a_menu_has_no_rows() {
    let model = running(vec![titled("3", vec![])]);
    assert!(model.slots()[0].rows().is_empty());
    assert!(model.slots()[0].selections().is_empty());
}

#[test]
fn the_chrome_is_the_declaration_and_the_fallback_title_is_the_title_else_the_app_name() {
    let symbol = StatusIcon::Symbol {
        symbol: "cloud.fill".to_owned(),
    };
    let model = running(vec![
        StatusItem {
            icon: Some(symbol.clone()),
            title: None,
            tooltip: Some("3 files waiting".to_owned()),
            label: Some("Sync".to_owned()),
            menu: vec![],
        },
        StatusItem {
            icon: Some(symbol.clone()),
            ..titled("3", vec![])
        },
    ]);
    assert_eq!(
        model.slots()[0].chrome(),
        &Chrome {
            icon: Some(symbol.clone()),
            pixels: None,
            title: None,
            tooltip: Some("3 files waiting".to_owned()),
            label: Some("Sync".to_owned()),
            fallback_title: APP.to_owned(),
        }
    );
    assert_eq!(
        model.slots()[1].chrome(),
        &Chrome {
            icon: Some(symbol),
            pixels: None,
            title: Some("3".to_owned()),
            tooltip: None,
            label: None,
            fallback_title: "3".to_owned(),
        }
    );
}

#[test]
fn the_stopped_menu_replaces_every_menu_and_keeps_the_chrome() {
    let items = vec![
        titled("with menu", vec![command(1, "Sync Now")]),
        titled("without", vec![]),
    ];
    let declared = running(items.clone());
    let stopped = model(items, SessionState::Stopped);
    let row = rows(2);
    for (slot, before) in stopped.slots().iter().zip(declared.slots()) {
        assert_eq!(slot.chrome(), before.chrome());
        assert_eq!(
            slot.rows(),
            [
                item(STOPPED_TEXT, false, None),
                Row::Separator,
                item("Open Notes", false, Some(row[0])),
                item("Quit Notes", false, Some(row[1])),
            ]
        );
        assert_eq!(
            slot.selections(),
            [
                Selection::Role(StatusRole::Open),
                Selection::Role(StatusRole::Quit),
            ]
        );
    }
}

#[test]
fn the_first_update_creates_every_slot_in_order_with_distinct_builds() {
    let mut installed = Installed::default();
    let changes = installed.update(running(vec![
        titled("a", vec![command(1, "One")]),
        titled("b", vec![command(2, "Two")]),
    ]));
    assert_eq!(
        changes,
        [
            SlotChange::Create(SlotIndex(0)),
            SlotChange::Create(SlotIndex(1)),
        ]
    );
    let [first, second] = installed.slots() else {
        panic!("two slots");
    };
    assert_ne!(first.build(), second.build());
    assert_ne!(first.build(), Build::default());
    assert_eq!(first.chrome().title.as_deref(), Some("a"));
    assert_eq!(second.rows(), [item("Two", false, Some(rows(1)[0]))]);
    assert_eq!(
        installed.resolve(tag_of(&installed, 0, "One")),
        Some(select(1))
    );
    assert_eq!(
        installed.resolve(tag_of(&installed, 1, "Two")),
        Some(select(2))
    );
}

#[test]
fn an_equal_declaration_changes_nothing() {
    let items = vec![titled("a", vec![command(1, "One")])];
    let mut installed = Installed::default();
    installed.update(running(items.clone()));
    let before = installed.slots().to_vec();
    assert_eq!(installed.update(running(items)), Vec::new());
    assert_eq!(installed.slots(), before);
}

#[test]
fn a_chrome_change_shows_the_chrome_only_and_keeps_the_menu_build() {
    let mut installed = Installed::default();
    installed.update(running(vec![titled("1", vec![command(1, "One")])]));
    let tag = tag_of(&installed, 0, "One");
    let changes = installed.update(running(vec![StatusItem {
        tooltip: Some("now 2".to_owned()),
        ..titled("2", vec![command(1, "One")])
    }]));
    assert_eq!(changes, [SlotChange::Chrome(SlotIndex(0))]);
    let slot = installed.slot(SlotIndex(0)).unwrap();
    assert_eq!(slot.chrome().title.as_deref(), Some("2"));
    assert_eq!(slot.chrome().tooltip.as_deref(), Some("now 2"));
    assert_eq!(slot.tag(row_of(slot.rows(), "One")), tag);
    assert_eq!(installed.resolve(tag), Some(select(1)));
}

#[test]
fn the_same_shape_with_new_tokens_swaps_the_table_and_keeps_the_native_menu() {
    let mut installed = Installed::default();
    installed.update(running(vec![titled(
        "a",
        vec![command(1, "One"), command(2, "Two")],
    )]));
    let open_menu = tag_of(&installed, 0, "Two");
    let changes = installed.update(running(vec![titled(
        "a",
        vec![
            command(7, "One"),
            StatusMenuItem::Command {
                item: token(8),
                label: "Two".to_owned(),
                checked: false,
                disabled: false,
                activates: true,
            },
        ],
    )]));
    assert_eq!(changes, Vec::new());
    assert_eq!(tag_of(&installed, 0, "Two"), open_menu);
    assert_eq!(
        installed.resolve(open_menu),
        Some(Selection::Command {
            item: token(8),
            activates: true,
        })
    );
}

#[test]
fn a_reshaped_menu_is_rebuilt_under_a_new_build_and_old_tags_resolve_nothing() {
    let before = vec![
        command(1, "One"),
        StatusMenuItem::Submenu {
            label: "More".to_owned(),
            items: vec![command(2, "Two")],
        },
    ];
    let disabled = |checked, disabled| StatusMenuItem::Command {
        item: token(1),
        label: "One".to_owned(),
        checked,
        disabled,
        activates: false,
    };
    let reshaped = [
        ("label", vec![command(1, "Uno"), before[1].clone()]),
        ("checked", vec![disabled(true, false), before[1].clone()]),
        ("disabled", vec![disabled(false, true), before[1].clone()]),
        (
            "added",
            vec![before[0].clone(), before[1].clone(), separator()],
        ),
        ("removed", vec![before[0].clone()]),
        ("moved", vec![before[1].clone(), before[0].clone()]),
        (
            "nested",
            vec![
                before[0].clone(),
                StatusMenuItem::Submenu {
                    label: "More".to_owned(),
                    items: vec![],
                },
                command(2, "Two"),
            ],
        ),
        (
            "role",
            vec![
                before[0].clone(),
                StatusMenuItem::Role {
                    role: StatusRole::Quit,
                },
            ],
        ),
    ];
    for (case, menu) in reshaped {
        let mut installed = Installed::default();
        installed.update(running(vec![titled("a", before.clone())]));
        let old = tag_of(&installed, 0, "Two");
        let old_build = installed.slots()[0].build();
        let changes = installed.update(running(vec![titled("a", menu)]));
        assert_eq!(changes, [SlotChange::Menu(SlotIndex(0))], "{case}");
        assert_ne!(installed.slots()[0].build(), old_build, "{case}");
        assert_eq!(installed.resolve(old), None, "{case}");
    }
}

#[test]
fn a_rebuilt_menu_resolves_its_new_rows() {
    let mut installed = Installed::default();
    installed.update(running(vec![titled("a", vec![command(1, "One")])]));
    installed.update(running(vec![titled(
        "a",
        vec![command(2, "Zero"), command(3, "One")],
    )]));
    assert_eq!(
        installed.resolve(tag_of(&installed, 0, "Zero")),
        Some(select(2))
    );
    assert_eq!(
        installed.resolve(tag_of(&installed, 0, "One")),
        Some(select(3))
    );
}

#[test]
fn slots_change_independently() {
    let mut installed = Installed::default();
    installed.update(running(vec![
        titled("a", vec![command(1, "One")]),
        titled("b", vec![command(2, "Two")]),
    ]));
    let first = tag_of(&installed, 0, "One");
    let changes = installed.update(running(vec![
        titled("a", vec![command(1, "One")]),
        titled("c", vec![command(2, "Deux")]),
    ]));
    assert_eq!(
        changes,
        [
            SlotChange::Chrome(SlotIndex(1)),
            SlotChange::Menu(SlotIndex(1)),
        ]
    );
    assert_eq!(installed.resolve(first), Some(select(1)));
}

#[test]
fn more_slots_are_created_after_the_kept_ones() {
    let mut installed = Installed::default();
    installed.update(running(vec![titled("a", vec![command(1, "One")])]));
    let kept = tag_of(&installed, 0, "One");
    let changes = installed.update(running(vec![
        titled("a", vec![command(1, "One")]),
        titled("b", vec![]),
        titled("c", vec![command(3, "Three")]),
    ]));
    assert_eq!(
        changes,
        [
            SlotChange::Create(SlotIndex(1)),
            SlotChange::Create(SlotIndex(2)),
        ]
    );
    assert_eq!(installed.resolve(kept), Some(select(1)));
    assert_eq!(
        installed.resolve(tag_of(&installed, 2, "Three")),
        Some(select(3))
    );
}

#[test]
fn fewer_slots_are_removed_from_the_end_and_their_tags_resolve_nothing() {
    let mut installed = Installed::default();
    installed.update(running(vec![
        titled("a", vec![command(1, "One")]),
        titled("b", vec![command(2, "Two")]),
        titled("c", vec![command(3, "Three")]),
    ]));
    let second = tag_of(&installed, 1, "Two");
    let third = tag_of(&installed, 2, "Three");
    let changes = installed.update(running(vec![titled("x", vec![command(1, "One")])]));
    assert_eq!(
        changes,
        [
            SlotChange::Chrome(SlotIndex(0)),
            SlotChange::Remove(SlotIndex(2)),
            SlotChange::Remove(SlotIndex(1)),
        ]
    );
    assert_eq!(installed.slots().len(), 1);
    assert_eq!(installed.slot(SlotIndex(1)), None);
    assert_eq!(installed.resolve(second), None);
    assert_eq!(installed.resolve(third), None);
    assert_eq!(
        installed.resolve(tag_of(&installed, 0, "One")),
        Some(select(1))
    );

    assert_eq!(
        installed.update(running(vec![])),
        [SlotChange::Remove(SlotIndex(0))]
    );
    assert!(installed.slots().is_empty());
}

#[test]
fn a_stop_rebuilds_every_menu_and_keeps_the_chrome() {
    let items = vec![titled("a", vec![command(1, "One")]), titled("b", vec![])];
    let mut installed = Installed::default();
    installed.update(running(items.clone()));
    let declared = tag_of(&installed, 0, "One");
    let changes = installed.update(model(items, SessionState::Stopped));
    assert_eq!(
        changes,
        [
            SlotChange::Menu(SlotIndex(0)),
            SlotChange::Menu(SlotIndex(1)),
        ]
    );
    assert_eq!(installed.resolve(declared), None);
    assert_eq!(
        installed.resolve(tag_of(&installed, 1, "Quit Notes")),
        Some(Selection::Role(StatusRole::Quit))
    );
}

#[test]
fn the_installed_items_stopped_keep_their_chrome_and_take_the_stopped_menu() {
    let items = vec![titled("a", vec![command(1, "One")]), titled("b", vec![])];
    let mut installed = Installed::default();
    assert!(installed.is_empty());
    assert_eq!(installed.stopped(APP), running(Vec::new()));
    installed.update(running(items.clone()));
    assert!(!installed.is_empty());
    assert_eq!(installed.stopped(APP), model(items, SessionState::Stopped));
}

#[test]
fn a_tag_packs_the_build_above_the_row() {
    let tag = Tag::from_native((5 << 16) | 7).unwrap();
    assert_eq!(Tag::new(tag.build(), tag.row()), tag);
    assert_eq!(tag.get(), (5 << 16) | 7);
    assert_eq!(
        Tag::new(tag.build(), Tag::from_native(9).unwrap().row()).get(),
        (5 << 16) | 9
    );
    assert_eq!(
        Tag::new(Tag::from_native(6 << 16).unwrap().build(), tag.row()).get(),
        (6 << 16) | 7
    );

    let mut installed = Installed::default();
    installed.update(running(vec![titled(
        "a",
        vec![command(1, "One"), command(2, "Two")],
    )]));
    assert_eq!(tag_of(&installed, 0, "One").get(), 1 << 16);
    assert_eq!(tag_of(&installed, 0, "Two").get(), (1 << 16) | 1);
}

#[test]
fn tags_stay_non_negative_at_the_largest_build_and_row() {
    let largest = Tag::from_native(i64::MAX).unwrap();
    assert_eq!(Tag::new(largest.build(), largest.row()).get(), i64::MAX);
    let row = Tag::from_native(0xFFFF).unwrap().row();
    assert_eq!(Tag::new(Build::default(), row).get(), 0xFFFF);
    assert_eq!(
        Tag::new(largest.build(), Tag::from_native(0).unwrap().row()).get(),
        i64::MAX - 0xFFFF
    );
    assert_eq!(Tag::from_native(-1), None);
    assert_eq!(Tag::from_native(i64::MIN), None);
}

#[test]
fn the_build_after_the_largest_wraps_to_one_and_build_zero_names_no_menu() {
    let first = Tag::from_native(1 << 16).unwrap().build();
    assert_eq!(Build::default().after(), first);
    assert_eq!(Tag::from_native(i64::MAX).unwrap().build().after(), first);
    assert_eq!(first.after(), Tag::from_native(2 << 16).unwrap().build());

    let mut installed = Installed::default();
    installed.update(running(vec![titled("a", vec![command(1, "One")])]));
    assert_eq!(installed.slots()[0].build(), first);
    assert_eq!(installed.resolve(Tag::from_native(0).unwrap()), None);
}

#[test]
fn a_tag_whose_row_has_no_entry_resolves_nothing() {
    let mut installed = Installed::default();
    installed.update(running(vec![titled(
        "a",
        vec![
            command(1, "One"),
            StatusMenuItem::Command {
                item: token(2),
                label: "Off".to_owned(),
                checked: false,
                disabled: true,
                activates: false,
            },
        ],
    )]));
    let slot = &installed.slots()[0];
    assert_eq!(slot.rows()[1], item("Off", false, None));
    let past = slot.tag(Tag::from_native(1).unwrap().row());
    assert_eq!(installed.resolve(past), None);
    let far = slot.tag(Tag::from_native(0xFFFF).unwrap().row());
    assert_eq!(installed.resolve(far), None);
}

/// The labels of `slot`'s rows, separators as `-`, submenu bounds as `[` and `]`.
fn labels(model: &StatusModel, slot: usize) -> Vec<String> {
    model.slots()[slot]
        .rows()
        .iter()
        .map(|row| match row {
            Row::Item { label, .. } => label.clone(),
            Row::Separator => "-".to_owned(),
            Row::SubmenuStart { .. } => "[".to_owned(),
            Row::SubmenuEnd => "]".to_owned(),
        })
        .collect()
}

#[test]
fn the_safety_net_gives_a_model_without_items_the_fallback_item() {
    let model = running(Vec::new()).with_safety_net(APP);
    let [slot] = model.slots() else {
        panic!("one fallback slot");
    };
    assert_eq!(slot.chrome().title.as_deref(), Some(APP));
    assert_eq!(slot.chrome().fallback_title, APP);
    assert_eq!(slot.chrome().icon, None);
    assert_eq!(labels(&model, 0), ["Open Notes", "Quit Notes"]);
    assert_eq!(
        slot.selections(),
        [
            Selection::Role(StatusRole::Open),
            Selection::Role(StatusRole::Quit),
        ]
    );
    assert_eq!(StatusModel::fallback(APP), model);
}

#[test]
fn a_stopped_model_without_items_gets_the_fallback_item_with_the_stopped_menu() {
    let model = model(Vec::new(), SessionState::Stopped).with_safety_net(APP);
    assert_eq!(model.slots().len(), 1);
    assert_eq!(model.slots()[0].chrome().title.as_deref(), Some(APP));
    assert_eq!(
        labels(&model, 0),
        [STOPPED_TEXT, "-", "Open Notes", "Quit Notes"]
    );
    let stopped = Installed::default().stopped(APP).with_safety_net(APP);
    assert_eq!(labels(&stopped, 0), labels(&model, 0));
}

#[test]
fn the_safety_net_appends_a_quit_to_the_first_menu_when_no_menu_has_one() {
    let model = running(vec![
        titled("a", vec![command(1, "One")]),
        titled("b", vec![command(2, "Two")]),
    ])
    .with_safety_net(APP);
    assert_eq!(labels(&model, 0), ["One", "-", "Quit Notes"]);
    assert_eq!(labels(&model, 1), ["Two"]);
    assert_eq!(
        model.slots()[0].selections(),
        [select(1), Selection::Role(StatusRole::Quit)]
    );
    let mut installed = Installed::default();
    installed.update(model);
    assert_eq!(
        installed.resolve(tag_of(&installed, 0, "Quit Notes")),
        Some(Selection::Role(StatusRole::Quit))
    );
}

#[test]
fn an_item_without_a_menu_gets_a_menu_of_just_quit() {
    let model = running(vec![titled("a", Vec::new())]).with_safety_net(APP);
    assert_eq!(labels(&model, 0), ["Quit Notes"]);
    assert_eq!(
        model.slots()[0].selections(),
        [Selection::Role(StatusRole::Quit)]
    );
}

#[test]
fn a_quit_anywhere_keeps_every_menu_as_declared() {
    let declared = vec![
        titled("a", vec![command(1, "One")]),
        titled(
            "b",
            vec![StatusMenuItem::Submenu {
                label: "More".to_owned(),
                items: vec![StatusMenuItem::Role {
                    role: StatusRole::Quit,
                }],
            }],
        ),
    ];
    assert_eq!(
        running(declared.clone()).with_safety_net(APP),
        running(declared)
    );
    let stopped = model(
        vec![titled("a", vec![command(1, "One")])],
        SessionState::Stopped,
    );
    assert_eq!(stopped.clone().with_safety_net(APP), stopped);
}

#[test]
fn the_first_declared_item_takes_the_fallback_s_place() {
    let mut installed = Installed::default();
    installed.update(StatusModel::fallback(APP));
    let open = tag_of(&installed, 0, "Open Notes");
    let changes = installed.update(
        running(vec![titled(
            "a",
            vec![StatusMenuItem::Role {
                role: StatusRole::Quit,
            }],
        )])
        .with_safety_net(APP),
    );
    assert_eq!(
        changes,
        [
            SlotChange::Chrome(SlotIndex(0)),
            SlotChange::Menu(SlotIndex(0)),
        ]
    );
    assert_eq!(installed.resolve(open), None);
    let changes = installed.update(running(Vec::new()).with_safety_net(APP));
    assert_eq!(
        changes,
        [
            SlotChange::Chrome(SlotIndex(0)),
            SlotChange::Menu(SlotIndex(0)),
        ]
    );
    assert_eq!(installed.slots()[0].chrome().title.as_deref(), Some(APP));
}

#[test]
fn a_full_menu_still_takes_the_appended_quit() {
    let full = u64::try_from(dekto_core::MAX_STATUS_MENU_ITEMS).unwrap();
    let menu = (1..=full).map(|value| command(value, "Row")).collect();
    let model = running(vec![titled("a", menu)]).with_safety_net(APP);
    let slot = &model.slots()[0];
    // The separator and Quit after every declared row.
    assert_eq!(
        slot.selections().len(),
        dekto_core::MAX_STATUS_MENU_ITEMS + 1
    );
    assert_eq!(slot.rows().len(), dekto_core::MAX_STATUS_MENU_ITEMS + 2);
    let mut installed = Installed::default();
    installed.update(model);
    assert_eq!(
        installed.resolve(tag_of(&installed, 0, "Quit Notes")),
        Some(Selection::Role(StatusRole::Quit))
    );
}
