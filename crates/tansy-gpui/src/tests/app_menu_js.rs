//! Protocol v30 menus through the production apply path and GPUI's fake clock.
use super::*;
use crate::app_menu::{self, MenuCommand, MenuDisabled};
use gpui::OwnedMenuItem;
use std::time::Duration;
use tansy_core::{MenuBar, MenuItemToken, MenuModifier, MenuShortcut};

fn token(value: u64) -> MenuItemToken {
    MenuItemToken::new(value).unwrap_or_else(|error| unreachable!("test token: {error}"))
}

fn command(value: u64, disabled: bool) -> tansy_core::MenuItem {
    tansy_core::MenuItem::Command {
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
            app_items: vec![tansy_core::MenuItem::Role {
                role: tansy_core::MenuRole::About,
            }],
            menus: vec![
                tansy_core::Menu::Custom {
                    label: "File".into(),
                    items: vec![
                        command(value, disabled),
                        tansy_core::MenuItem::Submenu {
                            label: "Nested".into(),
                            items: vec![tansy_core::MenuItem::Role {
                                role: tansy_core::MenuRole::Quit,
                            }],
                        },
                    ],
                },
                tansy_core::Menu::Standard {
                    standard: tansy_core::StandardMenu::Window,
                },
                tansy_core::Menu::Standard {
                    standard: tansy_core::StandardMenu::Edit,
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
    let (entity, cx) = app.add_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    cx.update(|window, _| window.activate_window());
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(17, true)])?;
    assert_eq!(names(cx), ["Notes", "File", "Window", "Edit"]);
    cx.cx.update(|cx| {
        let menus = cx.get_menus().unwrap_or_default();
        assert_eq!(menus.first().map(|menu| menu.items.len()), Some(10));
        assert!(matches!(menus.get(1).and_then(|menu| menu.items.first()), Some(OwnedMenuItem::Action { action, checked: true, .. }) if action.as_any().is::<MenuDisabled>()));
        assert!(!cx.is_action_available(&MenuDisabled { item: token(17) }));
        assert!(cx.is_action_available(&MenuCommand { item: token(17) }));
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
    cx.dispatch_action(MenuCommand { item: token(18) });
    // Old native menu tags may survive replacement in GPUI. JS owns stale-token filtering.
    cx.dispatch_action(MenuCommand { item: token(17) });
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    advance(cx, 250);
    let before = cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt);
    commit(
        cx,
        &entity,
        vec![declaration(1, false), declaration(2, false)],
    )?;
    let first = cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt);
    assert_eq!(first - before, 17); // Includes every repeated role action.
    for value in 3..103 {
        advance(cx, 1);
        commit(cx, &entity, vec![declaration(value, false)])?;
    }
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt),
        first
    );
    assert_eq!(selected(cx), "Command 2");
    advance(cx, 149);
    assert_eq!(selected(cx), "Command 2");
    advance(cx, 1);
    assert_eq!(selected(cx), "Command 102");
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt),
        first + (first - before)
    );
    advance(cx, 1000);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt),
        first + (first - before)
    );
    Ok(())
}

#[test]
fn budget_reports_once_keeps_last_bar_and_retains_new_declarations() -> TestResult {
    let mut app = TestAppContext::single();
    let diagnostics = Rc::new(RefCell::new(Vec::new()));
    let sink = diagnostics.clone();
    let (entity, cx) = app.add_window_view(move |window, cx| {
        let mut view = surface(Rc::new(|_| {}), window, cx);
        view.diagnostic = Rc::new(move |diagnostic| sink.borrow_mut().push(diagnostic));
        view
    });
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(1, false)])?;
    cx.update(|_, cx| {
        entity.update(cx, |view, _| {
            view.menu_budget.rebuilt = app_menu::RebuildBudget::CAP - 17;
        });
    });
    advance(cx, 250);
    commit(cx, &entity, vec![declaration(2, false)])?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt),
        app_menu::RebuildBudget::CAP
    );
    assert!(diagnostics.borrow().is_empty());
    advance(cx, 250);
    for value in 3..5 {
        commit(cx, &entity, vec![declaration(value, false)])?;
        advance(cx, 250);
    }
    assert_eq!(selected(cx), "Command 2");
    assert_eq!(*diagnostics.borrow(), [RenderDiagnostic::MenuBudget]);
    cx.update(|_, cx| {
        assert_eq!(
            entity.read(cx).tree.menu_bar(id(0)),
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
        "up down left right home end pageup pagedown enter escape tab space backspace delete"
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
            if let tansy_core::MenuItem::Command {
                shortcut: target, ..
            } = bar
                .app_items
                .first_mut()
                .unwrap_or_else(|| unreachable!("one test command"))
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
    let (entity, cx) = app.add_window_view(|window, cx| {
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
            tansy_core::WindowDeclaration {
                title: "Draft".into(),
                edited: true
            },
            tansy_core::WindowDeclaration {
                title: String::new(),
                edited: false
            },
            tansy_core::WindowDeclaration {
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
            .unwrap_or_else(|| unreachable!("Surface window"))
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let count = cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt);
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
        cx.update(|_, cx| entity.read(cx).menu_budget.rebuilt),
        count
    );
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.styled, before.styled);
    assert_eq!(after.layout_writes, before.layout_writes);
    assert_eq!(after.child_reads, before.child_reads);
    assert_eq!(after.measures, before.measures);
    Ok(())
}
