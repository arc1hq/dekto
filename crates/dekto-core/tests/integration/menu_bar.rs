//! Boundary and transaction coverage for root declarations.
use crate::support::wire::batch;
use dekto_core::*;
use serde_json::{Value, json};

fn declaration(items: Vec<Value>) -> Value {
    let mut value = json!({"app_items":[],"menus":[]});
    value["app_items"] = Value::Array(items);
    value
}

fn validate(menu: Value) -> Result<(), MenuBarError> {
    serde_json::from_value::<MenuBar>(menu).unwrap().validate()
}

fn command(item: usize, label: &str) -> Value {
    json!({"item":item,"label":label})
}

#[test]
fn counts_depth_labels_and_aggregate_boundaries() {
    for (count, valid) in [(1000, true), (1001, false)] {
        assert_eq!(
            serde_json::from_value::<MenuBar>(declaration(
                (0..count).map(|item| command(item, "x")).collect()
            ))
            .is_ok_and(|menu| menu.validate().is_ok()),
            valid
        );
    }
    for (count, valid) in [(16, true), (17, false)] {
        assert_eq!(
            validate(json!({"app_items":[],"menus":vec![json!({"standard":"edit"});count]}))
                .is_ok(),
            valid
        );
    }
    for (label, valid) in [
        ("x".repeat(256), true),
        ("x".repeat(257), false),
        (String::new(), false),
        ("é".repeat(128), true),
        ("é".repeat(129), false),
    ] {
        assert_eq!(
            validate(declaration(vec![command(1, &label)])).is_ok(),
            valid
        );
    }
    for control in (0..=31).chain(127..=159) {
        let label = format!("x{}", char::from_u32(control).unwrap());
        assert_eq!(
            validate(declaration(vec![command(1, &label)])),
            Err(MenuBarError::Label)
        );
    }
    for (extra, valid) in [(0, true), (1, false)] {
        let mut items = (0..256)
            .map(|item| command(item, &"x".repeat(256)))
            .collect::<Vec<_>>();
        if extra != 0 {
            items.push(command(256, "x"));
        }
        assert_eq!(validate(declaration(items)).is_ok(), valid);
    }
    let mut item = command(1, "x");
    for _ in 0..3 {
        item = json!({"label":"sub","items":[item]});
    }
    assert!(validate(declaration(vec![item.clone()])).is_ok());
    item = json!({"label":"sub","items":[item]});
    assert!(serde_json::from_value::<MenuBar>(declaration(vec![item])).is_err());
}

#[test]
fn shortcuts_tokens_and_exact_shapes() {
    for key in ["q", "h", "m", "w", "z", "x", "c", "v", "a"] {
        let item = json!({"item":1,"label":"x","shortcut":{"key":key,"mods":["cmd"]}});
        assert_eq!(
            validate(declaration(vec![item])),
            Err(MenuBarError::DuplicateShortcut)
        );
    }
    for (key, mods) in [("h", vec!["cmd", "alt"]), ("z", vec!["cmd", "shift"])] {
        assert_eq!(
            validate(declaration(vec![
                json!({"item":1,"label":"x","shortcut":{"key":key,"mods":mods}})
            ])),
            Err(MenuBarError::DuplicateShortcut)
        );
    }
    for (key, mods, valid) in [
        ("n", vec!["cmd"], true),
        ("n", vec!["ctrl", "alt", "shift"], true),
        ("n", vec![], false),
        ("n", vec!["alt"], false),
        ("n", vec!["shift", "cmd"], false),
        ("n", vec!["cmd", "cmd"], false),
        ("f20", vec![], true),
        ("f21", vec![], false),
        ("enter", vec!["cmd"], false),
        ("tab", vec!["cmd"], false),
        ("f01", vec![], false),
        ("🙂", vec!["cmd"], false),
        ("space", vec![], false),
    ] {
        assert_eq!(
            validate(declaration(vec![
                json!({"item":1,"label":"x","shortcut":{"key":key,"mods":mods}})
            ]))
            .is_ok(),
            valid
        );
    }
    assert_eq!(
        validate(declaration(vec![command(1, "x"), command(1, "y")])),
        Err(MenuBarError::DuplicateItem)
    );
    let item = json!({"item":1,"label":"x","shortcut":{"key":"n","mods":["cmd"]}});
    let mut duplicate = item.clone();
    duplicate["item"] = json!(2);
    assert_eq!(
        validate(declaration(vec![item, duplicate])),
        Err(MenuBarError::DuplicateShortcut)
    );
    for item in [
        json!({"item":9_007_199_254_740_992_u64,"label":"x"}),
        json!({"item":0.5,"label":"x"}),
        json!({"role":"unknown"}),
        json!({"role":"quit","label":"Override"}),
        json!({"separator":false}),
        json!({"label":"x","items":[],"disabled":true}),
        json!({"item":1,"label":"x","shortcut":null}),
    ] {
        assert!(serde_json::from_value::<MenuBar>(declaration(vec![item])).is_err());
    }
}

#[test]
fn root_storage_flags_rollback_and_title() {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0).unwrap()).unwrap();
    let menu = json!({"op":"menu_bar","root":0,"menu":declaration(vec![command(1,"x")])});
    let title = json!({"op":"window","root":0,"title":"Notes","edited":true});
    let changes = tree
        .apply(batch(vec![menu.clone(), title.clone()]))
        .unwrap();
    assert!(changes.menu_bar && changes.window && changes.live.is_empty());
    let changes = tree
        .apply(batch(vec![menu.clone(), title.clone()]))
        .unwrap();
    assert!(!changes.menu_bar && !changes.window);
    let before = tree.clone();
    let reset = json!({"op":"menu_bar","root":0,"menu":null});
    assert!(
        tree.apply(batch(vec![
            reset.clone(),
            json!({"op":"window","root":0,"title":"bad\n","edited":false})
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    let changes = tree.apply(batch(vec![reset.clone(), menu])).unwrap();
    assert!(!changes.menu_bar);
    assert!(tree.apply(batch(vec![reset])).unwrap().menu_bar);
    assert!(tree.menu_bar(NodeId::new(0).unwrap()).is_none());
    for (length, valid) in [(0, true), (1024, true), (1025, false)] {
        assert_eq!(
            tree.apply(batch(vec![
                json!({"op":"window","root":0,"title":"x".repeat(length),"edited":false})
            ]))
            .is_ok(),
            valid
        );
    }
    for (title, accepted) in [("é".repeat(512), true), ("é".repeat(513), false)] {
        assert_eq!(
            tree.apply(batch(vec![
                json!({"op":"window","root":0,"title":title,"edited":false})
            ]))
            .is_ok(),
            accepted
        );
    }
    for control in (0..=31).chain(127..=159) {
        let title = format!("x{}", char::from_u32(control).unwrap());
        assert!(
            tree.apply(batch(vec![
                json!({"op":"window","root":0,"title":title,"edited":false})
            ]))
            .is_err()
        );
    }
    assert!(
        tree.apply(batch(vec![json!({"op":"menu_bar","root":1,"menu":null})]))
            .is_err()
    );
    assert_eq!(std::mem::size_of::<Op>(), 128);
    assert_eq!(std::mem::size_of::<Props>(), 64);
    assert_eq!(std::mem::size_of::<PropsPatch>(), 120);
    assert_eq!(std::mem::size_of::<NodeChange>(), 32);
}

#[test]
fn hostile_input_is_bounded_and_selection_is_ordered() {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0).unwrap()).unwrap();
    let menu = declaration((0..10_000).map(|item| command(item, "x")).collect());
    assert!(serde_json::from_value::<MenuBar>(menu).is_err());
    // The streaming seed refuses an items field at depth four before visiting its value.
    let mut input = String::from("{\"item\":1,\"label\":\"x\"}");
    for _ in 0..50 {
        input = format!("{{\"label\":\"sub\",\"items\":[{input}]}}");
    }
    assert!(serde_json::from_str::<MenuItem>(&input).is_err());
    let event = Event {
        node: NodeId::new(0).unwrap(),
        kind: EventKind::MenuSelect {
            item: MenuItemToken::new(MAX_ID).unwrap(),
        },
    };
    assert_eq!(event.kind.delivery(), Delivery::Ordered);
    assert_eq!(event.kind.payload_bytes(), 0);
    assert_eq!(
        json!(event),
        json!({"node":0,"kind":"menu_select","item":MAX_ID,"priority":"discrete"})
    );
}

#[test]
fn every_closed_key_and_modifier_combination() {
    let mut keys = ('a'..='z')
        .chain('0'..='9')
        .chain("-=[]\\;',./`".chars())
        .map(|key| key.to_string())
        .collect::<Vec<_>>();
    keys.extend((1..=20).map(|number| format!("f{number}")));
    keys.extend(
        [
            "up",
            "down",
            "left",
            "right",
            "home",
            "end",
            "pageup",
            "pagedown",
            "escape",
            "space",
            "backspace",
            "delete",
        ]
        .map(str::to_owned),
    );
    let modifiers = [
        MenuModifier::Cmd,
        MenuModifier::Ctrl,
        MenuModifier::Alt,
        MenuModifier::Shift,
    ];
    for key in keys {
        for mask in 0..16 {
            let mods = modifiers
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, modifier)| *modifier)
                .collect::<Vec<_>>();
            let accepted = (key.len() != 1 && key != "space") || mask & 3 != 0;
            assert_eq!(
                MenuShortcut {
                    key: key.clone(),
                    mods
                }
                .is_valid(),
                accepted,
                "{key}/{mask}"
            );
        }
    }
}

#[test]
fn replacement_budget_and_multiple_roots_are_atomic() {
    let root = NodeId::new(0).unwrap();
    let mut tree = Tree::new();
    tree.add_root(root).unwrap();
    tree.add_root(NodeId::new(1).unwrap()).unwrap();
    let full = declaration(
        (0..256)
            .map(|item| command(item, &"x".repeat(256)))
            .collect(),
    );
    let set = json!({"op":"menu_bar","root":0,"menu":full});
    tree.apply(batch(vec![set.clone()])).unwrap();
    let original = tree.clone();
    let invalid = json!({"op":"menu_bar","root":0,"menu":declaration(vec![command(1,"")])});
    assert_eq!(
        tree.apply(batch(vec![
            json!({"op":"window","root":0,"title":"changed","edited":true}),
            invalid
        ])),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::MenuBar {
                root,
                reason: MenuBarError::Label
            }
        })
    );
    assert_eq!(tree, original);
    assert!(
        tree.apply(batch(vec![
            json!({"op":"menu_bar","root":0,"menu":null}),
            set.clone(),
            json!({"op":"destroy","id":65536})
        ]))
        .is_err()
    );
    assert_eq!(tree, original);
    assert!(!tree.apply(batch(vec![set])).unwrap().menu_bar);
    let first = json!({"op":"window","root":0,"title":"first","edited":false});
    tree.apply(batch(vec![first.clone()])).unwrap();
    assert!(
        !tree
            .apply(batch(vec![
                json!({"op":"window","root":0,"title":"second","edited":true}),
                first
            ]))
            .unwrap()
            .window
    );
    assert!(
        tree.apply(batch(vec![
            json!({"op":"menu_bar","root":1,"menu":declaration(vec![command(1,"x")])})
        ]))
        .unwrap()
        .menu_bar
    );
    tree.apply(batch(vec![
        json!({"op":"create","id":65536,"kind":{"view":{}}}),
    ]))
    .unwrap();
    assert_eq!(
        tree.apply(batch(vec![
            json!({"op":"menu_bar","root":65536,"menu":null})
        ])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind {
                id: NodeId::new(65536).unwrap()
            }
        })
    );
}

#[test]
fn rust_built_declarations_use_a_bounded_iterative_walk() {
    for (count, accepted) in [(1000, true), (1001, false), (10_000, false)] {
        let menu = MenuBar {
            app_items: vec![
                MenuItem::Separator {
                    separator: MenuSeparator
                };
                count
            ],
            menus: Vec::new(),
        };
        assert_eq!(menu.validate().is_ok(), accepted);
    }
    for (nesting, accepted) in [(3, true), (4, false), (50, false)] {
        let mut item = MenuItem::Role {
            role: MenuRole::Quit,
        };
        for _ in 0..nesting {
            item = MenuItem::Submenu {
                label: "sub".into(),
                items: vec![item],
            };
        }
        let menu = MenuBar {
            app_items: vec![item],
            menus: Vec::new(),
        };
        assert_eq!(menu.validate().is_ok(), accepted);
    }
}

#[test]
fn null_title_removes_declaration_and_rolls_back_atomically() {
    let root = NodeId::new(0).unwrap();
    let mut tree = Tree::new();
    tree.add_root(root).unwrap();
    let reset = json!({"op":"window","root":0,"title":null,"edited":false});
    assert!(!tree.apply(batch(vec![reset.clone()])).unwrap().window);
    assert!(tree.window_declaration(root).is_none());
    let title = json!({"op":"window","root":0,"title":"Notes","edited":true});
    tree.apply(batch(vec![title.clone()])).unwrap();
    let original = tree.clone();
    assert!(
        tree.apply(batch(vec![
            reset.clone(),
            json!({"op":"destroy","id":65536})
        ]))
        .is_err()
    );
    assert_eq!(tree, original);
    assert_eq!(
        tree.apply(batch(vec![
            json!({"op":"window","root":0,"title":null,"edited":true})
        ])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::WindowTitle { root }
        })
    );
    assert_eq!(tree, original);
    assert!(
        !tree
            .apply(batch(vec![reset.clone(), title]))
            .unwrap()
            .window
    );
    assert!(
        tree.apply(batch(vec![reset.clone(), reset.clone()]))
            .unwrap()
            .window
    );
    assert!(tree.window_declaration(root).is_none());
    assert!(!tree.apply(batch(vec![reset])).unwrap().window);
    assert!(
        tree.apply(batch(vec![
            json!({"op":"window","root":0,"title":"","edited":false})
        ]))
        .unwrap()
        .window
    );
    assert_eq!(
        tree.window_declaration(root),
        Some(&WindowDeclaration {
            title: String::new(),
            edited: false
        })
    );
}

#[test]
fn shortcut_count_boundary_and_typed_error() {
    for count in [128, 129] {
        let items = (0..count)
            .map(|item| {
                let key = char::from(b'a' + u8::try_from(item % 26).unwrap()).to_string();
                let mut mods = vec!["ctrl"];
                if (item / 26) & 1 != 0 {
                    mods.push("alt");
                }
                if (item / 26) & 2 != 0 {
                    mods.push("shift");
                }
                if (item / 26) & 4 != 0 {
                    mods.insert(0, "cmd");
                }
                json!({"item":item,"label":"x","shortcut":{"key":key,"mods":mods}})
            })
            .collect();
        assert_eq!(
            validate(declaration(items)),
            if count == 128 {
                Ok(())
            } else {
                Err(MenuBarError::ShortcutCount)
            }
        );
    }
    assert_eq!(json!(MenuBarError::ShortcutCount), json!("shortcut_count"));
}

/// The shortcut half of `fixtures/protocol/menu-shortcuts.json`, which the TypeScript
/// suite also reads: the hook's mirror of native's key set and reserved bindings.
#[derive(serde::Deserialize)]
struct ShortcutFixture {
    keys: ShortcutKeys,
    reserved: Vec<MenuShortcut>,
    refused: Vec<MenuShortcut>,
}

#[derive(serde::Deserialize)]
struct ShortcutKeys {
    /// Printable keys and space: valid only with cmd or ctrl.
    command: Vec<String>,
    /// Valid with any modifiers, or none.
    other: Vec<String>,
}

fn with_shortcut(shortcut: &MenuShortcut) -> Result<(), MenuBarError> {
    validate(declaration(vec![
        json!({"item":1,"label":"x","shortcut":shortcut}),
    ]))
}

#[test]
fn shared_shortcut_fixture_is_native_key_set_and_reserved_bindings() {
    let fixture: ShortcutFixture = serde_json::from_str(include_str!(
        "../../../../fixtures/protocol/menu-shortcuts.json"
    ))
    .unwrap();
    let modifiers = [
        MenuModifier::Cmd,
        MenuModifier::Ctrl,
        MenuModifier::Alt,
        MenuModifier::Shift,
    ];
    let mut reserved_seen = 0;
    for (key, needs_command) in (fixture.keys.command.iter().map(|key| (key, true)))
        .chain(fixture.keys.other.iter().map(|key| (key, false)))
    {
        for mask in 0..16 {
            let shortcut = MenuShortcut {
                key: key.clone(),
                mods: modifiers
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| mask & (1 << index) != 0)
                    .map(|(_, modifier)| *modifier)
                    .collect(),
            };
            let has_command = shortcut
                .mods
                .iter()
                .any(|modifier| matches!(modifier, MenuModifier::Cmd | MenuModifier::Ctrl));
            let expected = if fixture.reserved.contains(&shortcut) {
                reserved_seen += 1;
                Err(MenuBarError::DuplicateShortcut)
            } else if needs_command && !has_command {
                Err(MenuBarError::Shortcut)
            } else {
                Ok(())
            };
            assert_eq!(with_shortcut(&shortcut), expected, "{shortcut:?}");
        }
    }
    // Every reserved binding is a valid shortcut of the key set, met exactly once.
    assert_eq!(reserved_seen, fixture.reserved.len());
    for shortcut in &fixture.refused {
        assert_eq!(
            with_shortcut(shortcut),
            Err(MenuBarError::Shortcut),
            "{shortcut:?}"
        );
    }
    // The printable half is complete: no other single ASCII character is a key.
    for character in ' '..='~' {
        let key = character.to_string();
        assert_eq!(
            MenuShortcut {
                key: key.clone(),
                mods: vec![MenuModifier::Cmd],
            }
            .is_valid(),
            fixture.keys.command.contains(&key),
            "{key:?}"
        );
    }
}
