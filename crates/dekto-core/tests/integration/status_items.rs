//! The `status_items` declaration (TRAY-1): exact wire shapes, apply errors, the native
//! root rule, the change flag and rollback.
use crate::support::id;
use crate::support::wire::{apply, batch, rejects};
use dekto_core::*;
use serde_json::{Value, json};

fn declare(items: Value) -> Value {
    let mut op = json!({"op":"status_items","root":0});
    op["items"] = items;
    op
}

fn startup() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree
}

fn decodes(items: Value) -> bool {
    serde_json::from_value::<StatusItems>(items).is_ok()
}

fn item_decodes(item: Value) -> bool {
    decodes(Value::Array(vec![item]))
}

fn status_error(reason: StatusItemsError) -> Reason {
    Reason::StatusItems {
        root: id(0),
        reason,
    }
}

const FULL: &str = r#"{"op":"status_items","root":0,"items":[{"icon":{"symbol":"cloud.fill"},"title":"3","tooltip":"3 files waiting","label":"Sync","menu":[{"item":41,"label":"Sync Now"},{"item":42,"label":"Pause Syncing","checked":true},{"separator":true},{"item":43,"label":"Settings…","activates":true},{"label":"Recent","items":[{"item":44,"label":"a.txt","disabled":true}]},{"role":"open"},{"role":"quit"}]},{"icon":{"bundle":"icons/rec.png","template":false},"label":"Recording"}]}"#;

#[test]
fn the_op_decodes_and_encodes_its_exact_shape() {
    let op: Op = serde_json::from_str(FULL).unwrap();
    let Op::StatusItems { root, items } = &op else {
        panic!("decoded {op:?}");
    };
    assert_eq!(*root, id(0));
    assert_eq!(items.items.len(), 2);
    assert_eq!(
        items.items[1].icon,
        Some(StatusIcon::Bundle {
            bundle: "icons/rec.png".into(),
            template: false
        })
    );
    assert_eq!(
        items.items[0].menu[3],
        StatusMenuItem::Command {
            item: MenuItemToken::new(43).unwrap(),
            label: "Settings…".into(),
            checked: false,
            disabled: false,
            activates: true,
        }
    );
    assert_eq!(items.validate(), Ok(()));
    let full: Value = serde_json::from_str(FULL).unwrap();
    assert_eq!(serde_json::to_value(&op).unwrap(), full);
    // Defaults are omitted: a template bundle, false flags and an empty menu.
    let defaults = declare(json!([
        {"icon":{"bundle":"a.png","template":true},"menu":[]},
        {"title":"x","menu":[{"item":1,"label":"x","checked":false,"disabled":false,"activates":false}]},
    ]));
    let op: Op = serde_json::from_value(defaults).unwrap();
    assert_eq!(
        serde_json::to_value(&op).unwrap(),
        declare(json!([
            {"icon":{"bundle":"a.png"}},
            {"title":"x","menu":[{"item":1,"label":"x"}]},
        ]))
    );
    let empty: Op = serde_json::from_value(declare(json!([]))).unwrap();
    assert_eq!(
        empty,
        Op::StatusItems {
            root: id(0),
            items: Box::default()
        }
    );
}

#[test]
fn inexact_shapes_fail_decode() {
    for item in [
        json!({"title":null}),
        json!({"icon":null}),
        json!({"tooltip":null}),
        json!({"label":null}),
        json!({"menu":null}),
        json!({"title":1}),
        json!({"title":"x","badge":"1"}),
        json!(["x"]),
        json!("x"),
        json!({"icon":{}}),
        json!({"icon":{"symbol":"a","bundle":"a.png"}}),
        json!({"icon":{"symbol":"a","template":false}}),
        json!({"icon":{"template":false}}),
        json!({"icon":{"bundle":"a.png","template":null}}),
        json!({"icon":{"bundle":"a.png","template":"no"}}),
        json!({"icon":{"bundle":null}}),
        json!({"icon":{"file":"a.png"}}),
        json!({"icon":["bundle","a.png"]}),
    ] {
        assert!(!item_decodes(item.clone()), "{item}");
    }
    for duplicated in [
        r#"[{"title":"a","title":"b"}]"#,
        r#"[{"icon":{"symbol":"a","symbol":"b"}}]"#,
        r#"[{"title":"x","menu":[{"item":1,"item":2,"label":"x"}]}]"#,
        r#"[{"title":"x","menu":[],"menu":[]}]"#,
    ] {
        assert!(
            serde_json::from_str::<StatusItems>(duplicated).is_err(),
            "{duplicated}"
        );
    }
    let entry = |entry: Value| item_decodes(json!({"title":"x","menu":[entry]}));
    for refused in [
        json!({"item":1,"label":"x","shortcut":{"key":"n","mods":["cmd"]}}),
        json!({"item":1,"label":"x","shortcut":null}),
        json!({"item":1,"label":"x","checked":null}),
        json!({"item":1,"label":"x","activates":1}),
        json!({"item":1}),
        json!({"label":"x"}),
        json!({"item":0.5,"label":"x"}),
        json!({"item":9_007_199_254_740_992_u64,"label":"x"}),
        json!({"item":-1,"label":"x"}),
        json!({"item":1,"label":"x","items":[]}),
        json!({"role":"about"}),
        json!({"role":"Open"}),
        json!({"role":"quit","label":"Leave"}),
        json!({"role":"open","activates":true}),
        json!({"separator":false}),
        json!({"separator":true,"checked":false}),
        json!({"label":"x","items":[],"disabled":true}),
        json!({"label":"x","items":null}),
        json!({}),
        json!([1, "x"]),
    ] {
        assert!(!entry(refused.clone()), "{refused}");
    }
    for accepted in [
        json!({"item":0,"label":"x"}),
        json!({"item":MAX_ID,"label":"x","checked":true,"disabled":true,"activates":true}),
        json!({"role":"open"}),
        json!({"role":"quit"}),
        json!({"separator":true}),
        json!({"label":"x","items":[]}),
    ] {
        assert!(entry(accepted.clone()), "{accepted}");
    }
    for refused in [
        json!({"op":"status_items","root":0}),
        json!({"op":"status_items","root":0,"items":null}),
        json!({"op":"status_items","root":0,"items":{}}),
        json!({"op":"status_items","root":0,"items":[],"menu":null}),
    ] {
        assert!(
            serde_json::from_value::<Op>(refused.clone()).is_err(),
            "{refused}"
        );
    }
}

#[test]
fn decoding_stops_at_each_list_bound_and_before_too_deep_a_level() {
    let items = |count| Value::Array(vec![json!({"title":"x"}); count]);
    assert!(decodes(items(MAX_STATUS_ITEMS)));
    assert!(!decodes(items(MAX_STATUS_ITEMS + 1)));
    assert!(!decodes(items(10_000)));
    let menu = |count: usize| json!([{"title":"x","menu":(0..count).map(|item| json!({"item":item,"label":"x"})).collect::<Vec<_>>()}]);
    assert!(decodes(menu(MAX_STATUS_MENU_ITEMS)));
    assert!(!decodes(menu(MAX_STATUS_MENU_ITEMS + 1)));
    let mut entry = json!({"item":1,"label":"x"});
    for _ in 1..MAX_MENU_DEPTH {
        entry = json!({"label":"sub","items":[entry]});
    }
    assert!(item_decodes(json!({"title":"x","menu":[entry.clone()]})));
    entry = json!({"label":"sub","items":[entry]});
    assert!(!item_decodes(json!({"title":"x","menu":[entry]})));
    // The items key at the depth limit is refused before its value is read, so hostile
    // nesting never recurses.
    let mut input = String::from("{\"item\":1,\"label\":\"x\"}");
    for _ in 0..10_000 {
        input = format!("{{\"label\":\"sub\",\"items\":[{input}]}}");
    }
    assert!(serde_json::from_str::<StatusMenuItem>(&input).is_err());
}

#[test]
fn a_declaration_sets_the_flag_only_when_the_final_list_changes() {
    let mut tree = startup();
    let one = declare(json!([{"icon":{"symbol":"cloud"},"menu":[{"item":1,"label":"Sync"}]}]));
    let other = declare(json!([{"title":"2"}]));
    let none = declare(json!([]));
    // Declaring none when none is declared is no change.
    let changes = apply(&mut tree, json!([none])).unwrap();
    assert!(!changes.status_items && !changes.menu_bar);
    assert_eq!(tree.status_items(id(0)), None);
    let changes = apply(&mut tree, json!([one])).unwrap();
    assert!(changes.status_items && !changes.menu_bar && !changes.window);
    assert!(changes.live.is_empty());
    assert_eq!(
        tree.status_items(id(0)).unwrap().items[0].icon,
        Some(StatusIcon::Symbol {
            symbol: "cloud".into()
        })
    );
    // An equal declaration, and a change reverted in the same batch, change nothing.
    assert!(!apply(&mut tree, json!([one])).unwrap().status_items);
    assert!(
        !apply(&mut tree, json!([other, none, one]))
            .unwrap()
            .status_items
    );
    // A menu bar declaration does not set the status flag, nor the reverse.
    let menu = json!({"op":"menu_bar","root":0,"menu":{"app_items":[],"menus":[]}});
    let changes = apply(&mut tree, json!([menu])).unwrap();
    assert!(changes.menu_bar && !changes.status_items);
    let changes = apply(&mut tree, json!([other])).unwrap();
    assert!(changes.status_items && !changes.menu_bar);
    // An empty list removes the declaration: it equals never having declared.
    assert!(apply(&mut tree, json!([none])).unwrap().status_items);
    assert_eq!(tree.status_items(id(0)), None);
    assert!(!apply(&mut tree, json!([none])).unwrap().status_items);
}

#[test]
fn a_failed_batch_restores_the_previous_list() {
    let mut tree = startup();
    let first = declare(json!([{"title":"1"}]));
    apply(&mut tree, json!([first])).unwrap();
    let original = tree.clone();
    for later in [
        json!({"op":"destroy","id":65536}),
        declare(json!([{"title":""}])),
    ] {
        assert!(
            apply(
                &mut tree,
                json!([declare(json!([{"title":"2"}])), declare(json!([])), later])
            )
            .is_err()
        );
        assert_eq!(tree, original);
        assert_eq!(
            tree.status_items(id(0)).unwrap().items[0].title.as_deref(),
            Some("1")
        );
    }
}

#[test]
fn only_the_native_startup_root_declares_status_items() {
    let mut tree = startup();
    apply(
        &mut tree,
        json!([
            {"op":"open_window","root":1,"window":{"width":480,"height":360}},
            {"op":"create","id":65536,"kind":{"view":{}}},
        ]),
    )
    .unwrap();
    for (root, reason) in [
        (1, Reason::Kind { id: id(1) }),
        (65_536, Reason::Kind { id: id(65_536) }),
        (2, Reason::Missing { id: id(2) }),
    ] {
        for items in [json!([]), json!([{"title":"x"}])] {
            rejects(
                &mut tree,
                json!([{"op":"status_items","root":root,"items":items}]),
                0,
                reason.clone(),
            );
        }
    }
    // The root rule comes before validation.
    rejects(
        &mut tree,
        json!([{"op":"status_items","root":1,"items":[{"title":""}]}]),
        0,
        Reason::Kind { id: id(1) },
    );
    // A second native root may declare its own.
    tree.add_root(id(2)).unwrap();
    let changes = apply(
        &mut tree,
        json!([{"op":"status_items","root":2,"items":[{"title":"x"}]}]),
    )
    .unwrap();
    assert!(changes.status_items);
    assert!(tree.status_items(id(2)).is_some() && tree.status_items(id(0)).is_none());
    // Closing a window root leaves the main root's declaration alone.
    apply(&mut tree, json!([declare(json!([{"title":"main"}]))])).unwrap();
    apply(&mut tree, json!([{"op":"close_window","root":1}])).unwrap();
    assert!(tree.status_items(id(0)).is_some());
}

/// Declarations at each bound and one past it, with the reason the one past fails.
fn bound_cases() -> Vec<(Value, Option<StatusItemsError>)> {
    let menu = |entries: Vec<Value>| json!({"title":"x","menu":entries});
    let commands = |first: usize, count: usize, label: &str| -> Vec<Value> {
        (first..first + count)
            .map(|item| json!({"item":item,"label":label}))
            .collect()
    };
    let half = MAX_STATUS_MENU_ITEMS / 2;
    let label = "x".repeat(MAX_MENU_LABEL_BYTES);
    let budget_items = MAX_TOTAL_STATUS_LABEL_BYTES / MAX_MENU_LABEL_BYTES / 2;
    vec![
        (
            json!([
                menu(commands(0, half, "x")),
                menu(commands(half, half, "x"))
            ]),
            None,
        ),
        (
            json!([
                menu(commands(0, half, "x")),
                menu(commands(half, half + 1, "x"))
            ]),
            Some(StatusItemsError::Count),
        ),
        (
            json!([
                menu(commands(0, budget_items, &label)),
                menu(commands(budget_items, budget_items, &label))
            ]),
            None,
        ),
        (
            json!([
                menu(commands(0, budget_items, &label)),
                menu(
                    [
                        commands(budget_items, budget_items, &label),
                        commands(2 * budget_items, 1, "x")
                    ]
                    .concat()
                )
            ]),
            Some(StatusItemsError::LabelBudget),
        ),
        (json!([menu(commands(0, 1, &label))]), None),
        (
            json!([menu(commands(0, 1, &format!("{label}x")))]),
            Some(StatusItemsError::Label),
        ),
        (
            json!([menu(vec![json!({"label":"","items":[]})])]),
            Some(StatusItemsError::Label),
        ),
        (json!([{"title":"x".repeat(MAX_STATUS_TITLE_BYTES)}]), None),
        (
            json!([{"title":"x".repeat(MAX_STATUS_TITLE_BYTES + 1)}]),
            Some(StatusItemsError::Text),
        ),
        (
            json!([{"title":"x","tooltip":"\u{85}"}]),
            Some(StatusItemsError::Text),
        ),
        (
            json!([{"title":"x","label":""}]),
            Some(StatusItemsError::Text),
        ),
        (
            json!([{"icon":{"symbol":"a".repeat(MAX_STATUS_SYMBOL_BYTES)}}]),
            None,
        ),
        (
            json!([{"icon":{"symbol":"Wifi"}}]),
            Some(StatusItemsError::Symbol),
        ),
        (
            json!([{"icon":{"bundle":"x".repeat(MAX_STATUS_ICON_PATH_BYTES)}}]),
            None,
        ),
        (
            json!([{"icon":{"bundle":"x".repeat(MAX_STATUS_ICON_PATH_BYTES + 1)}}]),
            Some(StatusItemsError::Path),
        ),
        (
            json!([{"tooltip":"only a tooltip"}]),
            Some(StatusItemsError::Content),
        ),
        (
            json!([
                menu(vec![json!({"item":5,"label":"a"})]),
                menu(vec![json!({"item":5,"label":"b"})])
            ]),
            Some(StatusItemsError::DuplicateItem),
        ),
    ]
}

#[test]
fn every_bound_is_an_apply_error_with_its_reason() {
    for (items, refused) in bound_cases() {
        let mut tree = startup();
        let ops = json!([{"op":"window","root":0,"title":"t","edited":false}, declare(items)]);
        match refused {
            None => assert!(apply(&mut tree, ops).unwrap().status_items),
            Some(reason) => rejects(&mut tree, ops, 1, status_error(reason)),
        }
    }
}

/// Depth past the wire's limit is reachable only from a Rust-built op.
#[test]
fn depth_past_the_wire_limit_is_an_apply_error() {
    let mut entry = StatusMenuItem::Separator {
        separator: MenuSeparator,
    };
    for _ in 0..MAX_MENU_DEPTH {
        entry = StatusMenuItem::Submenu {
            label: "sub".into(),
            items: vec![entry],
        };
    }
    let deep = StatusItems {
        items: vec![StatusItem {
            icon: None,
            title: Some("x".into()),
            tooltip: None,
            label: None,
            menu: vec![entry],
        }],
    };
    let mut tree = startup();
    assert_eq!(
        tree.apply(crate::support::batch(vec![Op::StatusItems {
            root: id(0),
            items: Box::new(deep)
        }])),
        Err(ApplyError::Op {
            op: 0,
            reason: status_error(StatusItemsError::Depth)
        })
    );
}

#[test]
fn the_apply_error_round_trips_on_the_wire() {
    let error = ApplyError::Op {
        op: 3,
        reason: status_error(StatusItemsError::LabelBudget),
    };
    let wire = json!({"level":"op","op":3,"reason":{"code":"status_items","root":0,"reason":"label_budget"}});
    assert_eq!(serde_json::to_value(&error).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ApplyError>(wire).unwrap(), error);
    for reason in [
        json!({"code":"status_items","root":0}),
        json!({"code":"status_items","root":0,"reason":"shortcut"}),
        json!({"code":"status_items","root":0,"reason":"count","id":0}),
    ] {
        assert!(
            serde_json::from_value::<Reason>(reason.clone()).is_err(),
            "{reason}"
        );
    }
    let spellings: Vec<_> = <StatusItemsError as WireEnum>::SPELLINGS.to_vec();
    assert_eq!(
        spellings,
        [
            "count",
            "depth",
            "label",
            "label_budget",
            "text",
            "symbol",
            "path",
            "content",
            "duplicate_item"
        ]
    );
    assert_eq!(<StatusRole as WireEnum>::SPELLINGS, ["open", "quit"]);
    assert_eq!(
        batch(json!([declare(json!([]))])).ops.len(),
        1,
        "the op decodes inside a batch"
    );
}
