//! Protocol v30 menus through the production apply path and GPUI's fake clock.
use super::*;
use crate::app_menu::{self, MenuCommand, MenuDisabled};
use dekto_core::{MenuBar, MenuItemToken, MenuModifier, MenuShortcut};
use gpui::OwnedMenuItem;
use std::time::Duration;

fn token(value: u64) -> MenuItemToken {
    MenuItemToken::new(value).expect("test token")
}

/// The running surface's identity, as its declared menu items carry it.
fn session(cx: &gpui::App) -> Option<gpui::EntityId> {
    cx.try_global::<app_menu::CommandTarget>()
        .map(|target| target.session)
}

/// The action of the running surface's shortcut item `value`.
fn selection(cx: &gpui::App, value: u64) -> MenuCommand {
    MenuCommand {
        item: token(value),
        session: session(cx),
    }
}

/// The action of the running surface's item `value` without a shortcut.
fn unbound_selection(cx: &gpui::App, value: u64) -> app_menu::MenuUnboundCommand {
    app_menu::MenuUnboundCommand {
        item: token(value),
        session: session(cx),
    }
}

fn command(value: u64, disabled: bool) -> dekto_core::MenuItem {
    dekto_core::MenuItem::Command {
        item: token(value),
        label: format!("Command {value}"),
        shortcut: Some(MenuShortcut {
            key: "n".into(),
            mods: vec![MenuModifier::Cmd],
        }),
        checked: true,
        disabled,
    }
}

fn declaration(value: u64, disabled: bool) -> Op {
    Op::MenuBar {
        root: id(0),
        menu: Some(Box::new(MenuBar {
            app_items: vec![dekto_core::MenuItem::Role {
                role: dekto_core::MenuRole::About,
            }],
            menus: vec![
                dekto_core::Menu::Custom {
                    label: "File".into(),
                    items: vec![
                        command(value, disabled),
                        dekto_core::MenuItem::Submenu {
                            label: "Nested".into(),
                            items: vec![dekto_core::MenuItem::Role {
                                role: dekto_core::MenuRole::Quit,
                            }],
                        },
                    ],
                },
                dekto_core::Menu::Standard {
                    standard: dekto_core::StandardMenu::Window,
                },
                dekto_core::Menu::Standard {
                    standard: dekto_core::StandardMenu::Edit,
                },
            ],
        })),
    }
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    cx.run_until_parked();
}

fn names(cx: &mut gpui::VisualTestContext) -> Vec<String> {
    cx.cx.update(|cx| {
        cx.get_menus()
            .unwrap_or_default()
            .iter()
            .map(|menu| menu.name.to_string())
            .collect()
    })
}

fn selected(cx: &mut gpui::VisualTestContext) -> String {
    cx.cx.update(|cx| {
        let menus = cx.get_menus().unwrap_or_default();
        match menus.get(1).and_then(|menu| menu.items.first()) {
            Some(OwnedMenuItem::Action { name, .. }) => name.clone(),
            _ => unreachable!("custom command"),
        }
    })
}

#[test]
fn mapping_availability_selection_and_default_restore() -> TestResult {
    let mut app = TestAppContext::single();
    app.update(|cx| app_menu::install(cx, "Notes", Rc::new(app_menu::Recorded::default())))?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(17, true)])?;
    assert_eq!(names(cx), ["Notes", "File", "Window", "Edit"]);
    cx.cx.update(|cx| {
        let menus = cx.get_menus().unwrap_or_default();
        assert_eq!(menus.first().map(|menu| menu.items.len()), Some(10));
        assert!(matches!(menus.get(1).and_then(|menu| menu.items.first()), Some(OwnedMenuItem::Action { action, checked: true, .. }) if action.as_any().is::<MenuDisabled>()));
        assert!(!cx.is_action_available(&MenuDisabled { item: token(17) }));
        assert!(cx.is_action_available(&selection(cx, 17)));
        assert!(cx.is_action_available(&app_menu::Quit));
        assert!(!cx.is_action_available(&app_menu::About)); // No presenter installed in this window.
        assert!(!cx.is_action_available(&app_menu::Copy));
    });
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(18, false)])?;
    cx.cx.update(|cx| {
        let menus = cx.get_menus().unwrap_or_default();
        assert!(matches!(menus.get(1).and_then(|menu| menu.items.first()), Some(OwnedMenuItem::Action { action, checked: true, .. }) if action.as_any().is::<MenuCommand>()));
    });
    let action = cx.cx.update(|cx| selection(cx, 18));
    cx.dispatch_action(action);
    // Old native menu tags may survive replacement in GPUI. JS owns stale-token filtering.
    let action = cx.cx.update(|cx| selection(cx, 17));
    cx.dispatch_action(action);
    assert_eq!(
        *events.borrow(),
        vec![
            Event {
                node: id(0),
                kind: EventKind::MenuSelect { item: token(18) }
            },
            Event {
                node: id(0),
                kind: EventKind::MenuSelect { item: token(17) }
            }
        ]
    );
    advance(cx, 250);
    commit(
        cx,
        &entity,
        vec![Op::MenuBar {
            root: id(0),
            menu: None,
        }],
    )?;
    assert_eq!(names(cx), ["Notes", "Edit", "Window"]);
    Ok(())
}

#[test]
fn one_rebuild_per_batch_and_one_latest_trailing_rebuild() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    advance(cx, 250);
    let before = cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt);
    commit(
        cx,
        &entity,
        vec![declaration(1, false), declaration(2, false)],
    )?;
    let first = cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt);
    assert_eq!(first - before, 17); // Includes every repeated role action.
    for value in 3..103 {
        advance(cx, 1);
        commit(cx, &entity, vec![declaration(value, false)])?;
    }
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt),
        first
    );
    assert_eq!(selected(cx), "Command 2");
    advance(cx, 149);
    assert_eq!(selected(cx), "Command 2");
    advance(cx, 1);
    assert_eq!(selected(cx), "Command 102");
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt),
        first + (first - before)
    );
    advance(cx, 1000);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt),
        first + (first - before)
    );
    Ok(())
}

fn assert_default_native_bar(cx: &gpui::App) -> TestResult {
    let actual = cx.get_menus().unwrap_or_default();
    let expected = app_menu::menus("Dekto");
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(&expected) {
        assert_eq!(actual.name, expected.name);
        assert_eq!(actual.disabled, expected.disabled);
        assert_eq!(actual.items.len(), expected.items.len());
        for (actual, expected) in actual.items.iter().zip(&expected.items) {
            match (actual, expected) {
                (
                    OwnedMenuItem::Action {
                        name,
                        action,
                        os_action,
                        checked,
                        disabled,
                    },
                    gpui::MenuItem::Action {
                        name: expected_name,
                        action: expected_action,
                        os_action: expected_os,
                        checked: expected_checked,
                        disabled: expected_disabled,
                    },
                ) => {
                    assert_eq!(name, expected_name.as_ref());
                    assert!(action.partial_eq(expected_action.as_ref()));
                    assert!(os_action == expected_os);
                    assert_eq!(checked, expected_checked);
                    assert_eq!(disabled, expected_disabled);
                    assert!(
                        cx.key_bindings()
                            .borrow()
                            .bindings_for_action(action.as_ref())
                            .count()
                            <= 1
                    );
                }
                (OwnedMenuItem::Separator, gpui::MenuItem::Separator) => {}
                (OwnedMenuItem::SystemMenu(actual), gpui::MenuItem::SystemMenu(expected)) => {
                    assert_eq!(actual.name, expected.name);
                    assert!(actual.menu_type == expected.menu_type);
                }
                _ => unreachable!("exact stage-0 item"),
            }
        }
    }
    assert_eq!(
        cx.key_bindings()
            .borrow()
            .bindings_for_action(&selection(cx, 2))
            .count(),
        0
    );
    let expected = app_menu::bindings(app_menu::default_shortcuts(), cx)?;
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    assert_eq!(keymap.bindings().count(), expected.len());
    for (actual, expected) in keymap.bindings().zip(&expected) {
        assert!(actual.action().partial_eq(expected.action()));
        assert_eq!(actual.keystrokes(), expected.keystrokes());
    }
    Ok(())
}

#[test]
fn budget_reports_once_restores_defaults_and_retains_new_declarations() -> TestResult {
    let mut app = TestAppContext::single();
    let diagnostics = Rc::new(RefCell::new(Vec::new()));
    let sink = diagnostics.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        let view = surface(Rc::new(|_| {}), window, cx);
        view.core.update(cx, |core, _| {
            core.diagnostic = Rc::new(move |diagnostic| sink.borrow_mut().push(diagnostic));
        });
        view
    });
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(1, false)])?;
    cx.update(|_, cx| {
        entity.update(cx, |view, cx| {
            view.core.update(cx, |core, _| {
                core.menu_budget.rebuilt = app_menu::RebuildBudget::CAP - 17;
            });
        });
    });
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(2, false)])?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt),
        app_menu::RebuildBudget::CAP
    );
    assert!(diagnostics.borrow().is_empty());
    advance(cx, 250);
    for value in 3..5 {
        commit(cx, &entity, vec![declaration(value, false)])?;
        advance(cx, 250);
    }
    assert_eq!(names(cx), ["Dekto", "Edit", "Window"]);
    cx.cx.update(|cx| assert_default_native_bar(cx))?;
    let final_count = cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt);
    assert_eq!(
        final_count,
        app_menu::RebuildBudget::CAP + app_menu::action_count(&app_menu::menus("Dekto"))
    );
    advance(cx, 1000);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt),
        final_count
    );
    assert_eq!(*diagnostics.borrow(), [RenderDiagnostic::MenuBudget]);
    cx.update(|_, cx| {
        assert_eq!(
            entity.read(cx).tree(cx).menu_bar(id(0)),
            match declaration(4, false) {
                Op::MenuBar { menu, .. } => menu,
                _ => unreachable!(),
            }
            .as_deref()
        );
    });
    Ok(())
}

#[test]
fn every_closed_key_and_modifier_combination_loads() -> TestResult {
    let cx = TestAppContext::single();
    let mut keys: Vec<String> = "abcdefghijklmnopqrstuvwxyz0123456789-=[]\\;',./`"
        .chars()
        .map(|key| key.to_string())
        .collect();
    keys.extend((1..=20).map(|number| format!("f{number}")));
    keys.extend(
        "up down left right home end pageup pagedown escape space backspace delete"
            .split_whitespace()
            .map(str::to_owned),
    );
    for key in keys {
        for mask in 0..16 {
            let mods = [
                MenuModifier::Cmd,
                MenuModifier::Ctrl,
                MenuModifier::Alt,
                MenuModifier::Shift,
            ]
            .into_iter()
            .enumerate()
            .filter_map(|(index, modifier)| ((mask & (1 << index)) != 0).then_some(modifier))
            .collect();
            let shortcut = MenuShortcut {
                key: key.clone(),
                mods,
            };
            if !shortcut.is_valid() {
                continue;
            }
            let mut bar = MenuBar {
                app_items: vec![command(1, false)],
                menus: vec![],
            };
            if let dekto_core::MenuItem::Command {
                shortcut: target, ..
            } = bar.app_items.first_mut().expect("one test command")
            {
                *target = Some(shortcut);
            }
            cx.update(|cx| app_menu::declared_menus(Some(&bar), "Notes", cx))?;
        }
    }
    Ok(())
}

#[test]
fn titles_apply_and_absence_restores_the_launch_title() -> TestResult {
    let mut app = TestAppContext::single();
    let effects = Rc::new(app_menu::Recorded::default());
    app.update(|cx| app_menu::install(cx, "Notes", effects.clone()))?;
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        let mut view = surface(Rc::new(|_| {}), window, cx);
        view.launch_title = "Launch title".into();
        view
    });
    commit(
        cx,
        &entity,
        vec![Op::Window {
            root: id(0),
            title: Some("Draft".into()),
            edited: true,
        }],
    )?;
    commit(
        cx,
        &entity,
        vec![Op::Window {
            root: id(0),
            title: Some(String::new()),
            edited: false,
        }],
    )?;
    commit(
        cx,
        &entity,
        vec![Op::Window {
            root: id(0),
            title: None,
            edited: false,
        }],
    )?;
    assert_eq!(
        *effects.window_declarations.borrow(),
        [
            dekto_core::WindowDeclaration {
                title: "Draft".into(),
                edited: true
            },
            dekto_core::WindowDeclaration {
                title: String::new(),
                edited: false
            },
            dekto_core::WindowDeclaration {
                title: "Launch title".into(),
                edited: false
            },
        ]
    );
    Ok(())
}

#[test]
fn native_roles_keep_edit_about_quit_and_sheet_gating_with_a_js_bar() -> TestResult {
    let mut app = TestAppContext::single();
    let effects = Rc::new(app_menu::Recorded::default());
    app.update(|cx| app_menu::install(cx, "Notes", effects.clone()))?;
    let mut field = super::typing::field(&mut app, "hello", |_| {})?;
    let specifications = Rc::new(RefCell::new(Vec::new()));
    let sink = specifications.clone();
    let answers = Rc::new(RefCell::new(Vec::new()));
    let replies = answers.clone();
    let presenter: crate::prompt::Presenter = Rc::new(move |spec, _, _| {
        sink.borrow_mut().push(spec);
        let (sender, receiver) = async_channel::bounded(1);
        replies.borrow_mut().push(sender);
        crate::prompt::Presented {
            answer: Box::pin(async move { receiver.recv().await.ok() }),
            end_sheet: None,
        }
    });
    let handle = field.cx.update(|window, _| {
        window
            .window_handle()
            .downcast::<Surface>()
            .expect("Surface window")
    });
    app.update(|cx| {
        crate::prompt::Controller::install(cx, handle, id(0), presenter, Rc::new(|_, _| {}))
    });
    field.cx.update(|window, _| {
        window.activate_window();
        window.refresh();
    });
    advance(&mut field.cx, 250);
    commit(&mut field.cx, &field.entity, vec![declaration(1, false)])?;
    field.cx.dispatch_action(app_menu::SelectAll);
    field.cx.dispatch_action(app_menu::Copy);
    assert_eq!(
        field
            .cx
            .cx
            .update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("hello")
    );
    field.cx.dispatch_action(app_menu::About);
    field.cx.run_until_parked();
    assert_eq!(specifications.borrow().len(), 1);
    field.cx.cx.update(|cx| {
        assert!(!cx.is_action_available(&app_menu::Copy));
        assert!(!cx.is_action_available(&app_menu::CloseWindow));
        assert!(cx.is_action_available(&app_menu::Quit));
    });
    field.cx.dispatch_action(app_menu::Quit);
    assert_eq!(effects.counts().quit, 1);
    Ok(())
}

#[test]
fn startup_interval_equal_declarations_and_native_only_work() -> TestResult {
    let mut app = TestAppContext::single();
    app.update(|cx| app_menu::install(cx, "Notes", Rc::new(app_menu::Recorded::default())))?;
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            super::fixtures::view(65536, Props::default()),
            super::fixtures::append(0, 65536),
        ],
    )?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(cx, &entity, vec![declaration(1, false)])?;
    assert_eq!(names(cx), ["Notes", "Edit", "Window"]);
    advance(cx, 249);
    assert_eq!(names(cx), ["Notes", "Edit", "Window"]);
    advance(cx, 1);
    assert_eq!(selected(cx), "Command 1");
    let count = cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt);
    commit(
        cx,
        &entity,
        vec![
            declaration(1, false),
            Op::Window {
                root: id(0),
                title: Some("Draft".into()),
                edited: true,
            },
        ],
    )?;
    advance(cx, 250);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).core.read(cx).menu_budget.rebuilt),
        count
    );
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.styled, before.styled);
    assert_eq!(after.layout_writes, before.layout_writes);
    assert_eq!(after.child_reads, before.child_reads);
    assert_eq!(after.measures, before.measures);
    Ok(())
}

#[test]
fn omitted_standard_menus_keep_default_positions() -> TestResult {
    let app = TestAppContext::single();
    for custom in [false, true] {
        let bar = MenuBar {
            app_items: vec![],
            menus: if custom {
                vec![dekto_core::Menu::Custom {
                    label: "File".into(),
                    items: vec![],
                }]
            } else {
                vec![]
            },
        };
        let (mapped, _) = app.update(|cx| app_menu::declared_menus(Some(&bar), "Notes", cx))?;
        let names: Vec<_> = mapped.iter().map(|menu| menu.name.as_ref()).collect();
        assert_eq!(
            names,
            if custom {
                vec!["Notes", "Edit", "File", "Window"]
            } else {
                vec!["Notes", "Edit", "Window"]
            }
        );
    }
    Ok(())
}

#[test]
fn named_keys_have_native_menu_equivalents() {
    // Mirrored from pinned Zed 58e29b6 crates/gpui_macos/src/events.rs:46,
    // key_to_menu_equivalent. Other names pass through literally and cannot match.
    let mut mapped = vec![
        "space",
        "backspace",
        "escape",
        "up",
        "down",
        "left",
        "right",
        "pageup",
        "pagedown",
        "home",
        "end",
        "delete",
        "insert",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    mapped.extend((1..=35).map(|number| format!("f{number}")));
    let mut candidates = mapped.clone();
    candidates.extend(["enter".into(), "tab".into()]);
    let accepted = candidates
        .into_iter()
        .filter(|key| {
            MenuShortcut {
                key: key.clone(),
                mods: vec![MenuModifier::Cmd],
            }
            .is_valid()
        })
        .collect::<Vec<_>>();
    mapped.retain(|key| {
        key != "insert"
            && key
                .strip_prefix('f')
                .and_then(|number| number.parse::<u8>().ok())
                .is_none_or(|number| number <= 20)
    });
    assert_eq!(accepted, mapped);
}

#[test]
fn native_shortcut_lookup_is_bounded_through_real_mapping() -> TestResult {
    fn query(menus: &[gpui::Menu], keymap: &gpui::Keymap) {
        for menu in menus {
            for item in &menu.items {
                match item {
                    gpui::MenuItem::Action { action, .. } => {
                        // AppKit's find_or_first exhausts the iterator: label predicates are false.
                        let _ = keymap.bindings_for_action(action.as_ref()).count();
                    }
                    gpui::MenuItem::Submenu(menu) => query(std::slice::from_ref(menu), keymap),
                    _ => {}
                }
            }
        }
    }
    let app = TestAppContext::single();
    // Stress the mapper above the wire's 1000-item bound, independently of validation.
    for disabled in [false, true] {
        let bar = MenuBar {
            app_items: (0..10_000)
                .map(|item| dekto_core::MenuItem::Command {
                    item: token(item),
                    label: "x".into(),
                    checked: false,
                    disabled,
                    shortcut: (item < 128).then(|| MenuShortcut {
                        key: format!("f{}", item % 20 + 1),
                        mods: [
                            MenuModifier::Cmd,
                            MenuModifier::Ctrl,
                            MenuModifier::Alt,
                            MenuModifier::Shift,
                        ]
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, modifier)| {
                            ((item / 20) & (1 << index) != 0).then_some(modifier)
                        })
                        .collect(),
                    }),
                })
                .collect(),
            menus: vec![],
        };
        let (mapped, bindings) =
            app.update(|cx| app_menu::declared_menus(Some(&bar), "Notes", cx))?;
        let keymap = gpui::Keymap::new(bindings);
        app_menu::PAYLOAD_COMPARISONS.set(0);
        query(&mapped, &keymap);
        let comparisons = app_menu::PAYLOAD_COMPARISONS.get();
        assert_eq!(comparisons, 128 * 128);
        assert!(
            comparisons <= 128 * 128 + 2 * 10_000,
            "{comparisons} comparisons"
        );
    }
    Ok(())
}

#[test]
fn unbound_commands_keep_selection_and_disabled_availability() -> TestResult {
    let mut app = TestAppContext::single();
    app.update(|cx| app_menu::install(cx, "Notes", Rc::new(app_menu::Recorded::default())))?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    advance(cx, 250);
    let mut bar = MenuBar {
        app_items: vec![command(1, false), command(2, true)],
        menus: vec![],
    };
    for item in &mut bar.app_items {
        if let dekto_core::MenuItem::Command { shortcut, .. } = item {
            *shortcut = None;
        }
    }
    commit(
        cx,
        &entity,
        vec![Op::MenuBar {
            root: id(0),
            menu: Some(Box::new(bar)),
        }],
    )?;
    cx.cx.update(|cx| {
        assert!(cx.is_action_available(&unbound_selection(cx, 1)));
        assert!(!cx.is_action_available(&app_menu::MenuUnboundDisabled { item: token(2) }));
        let menus = cx.get_menus().unwrap_or_default();
        let app = menus.first().expect("App menu");
        for (label, enabled) in [("Command 1", true), ("Command 2", false)] {
            let action = app
                .items
                .iter()
                .find_map(|item| match item {
                    OwnedMenuItem::Action { name, action, .. } if name == label => Some(action),
                    _ => None,
                })
                .expect("mapped test command");
            assert_eq!(cx.is_action_available(action.as_ref()), enabled);
        }
    });
    let action = cx.cx.update(|cx| unbound_selection(cx, 1));
    cx.dispatch_action(action);
    assert_eq!(
        *events.borrow(),
        [Event {
            node: id(0),
            kind: EventKind::MenuSelect { item: token(1) }
        }]
    );
    Ok(())
}
