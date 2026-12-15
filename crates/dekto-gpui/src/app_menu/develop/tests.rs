//! The `Develop` menu: where it is, whose Cmd-R it is, and that `Reload` works whatever the
//! app is doing. That it works while JS is blocked is shown with a real engine, in
//! `crates/dekto-runner/src/dev/tests/reload.rs`.
use super::file_dialog::{Results, dialog, on_main, open_dialog, save_dialog};
use super::fixtures::{append, sized, view};
use super::session_states::alert;
use super::session_support::{Stage, first_batch};
use super::windows::{SECOND, second_window};
use super::*;
use crate::DevelopMenu;
use crate::app_menu::develop::{self, Reload};
use crate::app_menu::{self, RebuildBudget, Recorded};
use crate::headless::menu_keys;
use dekto_core::files::DialogRequest;
use dekto_core::{
    Menu, MenuBar, MenuItem, MenuItemToken, MenuModifier, MenuShortcut, TextInputProps,
};
use gpui::OwnedMenuItem;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const NODE: u64 = 70_000;

/// How often `Reload` asked.
#[derive(Clone, Default)]
struct Asked(Arc<AtomicUsize>);

impl Asked {
    fn menu(&self) -> DevelopMenu {
        let count = self.0.clone();
        DevelopMenu::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        })
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

/// An app whose bars have the menu, with no bar yet.
fn developing(asked: &Asked) -> TestAppContext {
    let app = TestAppContext::single();
    app.update(|cx| develop::install(Some(asked.menu()), cx));
    app
}

/// A running session under `dekto dev`, its first batch on screen and a menu rebuild due.
fn stage(asked: &Asked) -> Result<Stage, Box<dyn Error>> {
    let mut stage = Stage::open_in(developing(asked))?;
    stage.commit(first_batch().ops);
    stage.advance(250);
    Ok(stage)
}

fn labels(stage: &mut Stage) -> Vec<String> {
    stage.cx.cx.update(|cx| menu_keys::labels("cmd-r", cx))
}

/// Presses Cmd-R, then chooses the item, and returns how often each asked.
fn both_ways(stage: &mut Stage, asked: &Asked) -> [usize; 2] {
    let before = asked.count();
    stage.cx.cx.update(|cx| menu_keys::press("cmd-r", cx));
    stage.park();
    let pressed = asked.count();
    stage.cx.cx.update(|cx| menu_keys::choose("Reload", cx));
    stage.park();
    [pressed - before, asked.count() - pressed]
}

fn command(value: u64, key: &str, mods: Vec<MenuModifier>, disabled: bool) -> MenuItem {
    MenuItem::Command {
        item: MenuItemToken::new(value).expect("test token"),
        label: "Refresh mail".into(),
        shortcut: Some(MenuShortcut {
            key: key.into(),
            mods,
        }),
        checked: false,
        disabled,
    }
}

fn cmd_r(disabled: bool) -> MenuItem {
    command(1, "r", vec![MenuModifier::Cmd], disabled)
}

/// A bar with one menu of `items`.
fn bar(items: Vec<MenuItem>) -> MenuBar {
    MenuBar {
        app_items: vec![],
        menus: vec![Menu::Custom {
            label: "Mail".into(),
            items,
        }],
    }
}

/// Has the running session declare `menu`, and lets the rebuild it makes due run.
fn declare(stage: &mut Stage, menu: Option<MenuBar>) {
    stage.commit(vec![Op::MenuBar {
        root: id(0),
        menu: menu.map(Box::new),
    }]);
    stage.advance(250);
}

#[test]
fn a_process_without_the_option_has_no_menu_no_item_and_no_shortcut() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    stage.advance(250);
    for menu in [None, Some(bar(vec![]))] {
        declare(&mut stage, menu);
        assert!(!stage.menus().iter().any(|name| name == "Develop"));
        assert!(labels(&mut stage).is_empty());
        stage.cx.cx.update(|cx| {
            assert!(!cx.is_action_available(&Reload));
            assert!(!menu_keys::choose("Reload", cx));
        });
    }
    Ok(())
}

#[test]
fn the_menu_comes_after_the_app_s_own_in_every_bar() -> TestResult {
    let asked = Asked::default();
    let mut stage = Stage::open_in(developing(&asked))?;
    // The startup bar, before any commit.
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window", "Develop"]);
    stage.commit(first_batch().ops);
    stage.advance(250);
    declare(&mut stage, Some(bar(vec![])));
    assert_eq!(
        stage.menus(),
        ["Notes", "Edit", "Mail", "Window", "Develop"]
    );
    declare(&mut stage, None);
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window", "Develop"]);
    let items = stage.cx.cx.update(|cx| {
        let menus = cx.get_menus().unwrap_or_default();
        let develop = menus.last().expect("the Develop menu");
        develop
            .items
            .iter()
            .map(|item| match item {
                OwnedMenuItem::Action { name, .. } => name.clone(),
                other => panic!("not an item: {}", std::any::type_name_of_val(other)),
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(items, ["Reload"]);
    assert_eq!(labels(&mut stage), ["Reload"]);
    assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    Ok(())
}

#[test]
fn the_shortcut_is_a_label_as_every_other_so_the_window_gets_the_key_first() -> TestResult {
    let asked = Asked::default();
    let mut stage = stage(&asked)?;
    let mut props = TextInputProps::default();
    *props.props.style = sized(200.0, 30.0);
    stage.commit(vec![
        Op::Create {
            id: id(NODE),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(0, NODE),
    ]);
    // Not matched at key time, whatever has the focus.
    for keys in ["cmd-r", "tab cmd-r"] {
        stage.cx.simulate_keystrokes(keys);
        stage.park();
        assert_eq!(asked.count(), 0, "{keys}");
    }
    // Nothing in the window takes it either, so it reaches the menu.
    assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    Ok(())
}

/// What the person sees while they ask.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Up {
    Alert,
    About,
    Panel,
    /// A panel on a window the session opened beside its main one.
    PanelBeside,
    /// A sheet of the app's own.
    Sheet,
    /// The session failed: its frame stays, as it does until the error screen comes.
    Failed,
}

#[test]
fn reload_asks_whatever_is_up() -> TestResult {
    for up in [
        Up::Alert,
        Up::About,
        Up::Panel,
        Up::PanelBeside,
        Up::Sheet,
        Up::Failed,
    ] {
        let asked = Asked::default();
        let mut stage = stage(&asked)?;
        let results = Results::default();
        match up {
            Up::Alert => stage.handle().alert_blocking(alert())?,
            Up::About => stage.cx.dispatch_action(app_menu::About),
            Up::Panel => dialog(&stage, on_main(open_dialog(false, false)), &results),
            Up::PanelBeside => {
                stage.commit(second_window());
                let request = DialogRequest {
                    root: id(SECOND),
                    kind: save_dialog(),
                };
                dialog(&stage, request, &results);
            }
            Up::Sheet => stage.commit(vec![
                view(
                    NODE,
                    Props {
                        view: dekto_core::Layer::Sheet(dekto_core::SheetLayer { open: true })
                            .into(),
                        style: sized(200.0, 100.0).into(),
                        ..Props::default()
                    },
                ),
                append(0, NODE),
            ]),
            Up::Failed => stage.commit(vec![Op::Destroy { id: id(99_999) }]),
        }
        stage.park();
        let (native_sheet, failed) = stage.read_with(|surface, cx| {
            let core = surface.core.read(cx);
            (core.sheet_open.get(), core.failed)
        });
        assert_eq!(
            native_sheet,
            !matches!(up, Up::Sheet | Up::Failed),
            "{up:?}"
        );
        assert_eq!(failed, up == Up::Failed, "{up:?}");
        assert_eq!(both_ways(&mut stage, &asked), [1, 1], "{up:?}");
    }
    Ok(())
}

#[test]
fn reload_asks_with_no_window_open() -> TestResult {
    let asked = Asked::default();
    let app = developing(&asked);
    app.update(|cx| app_menu::install(cx, "Notes", Rc::new(Recorded::default())))?;
    assert_eq!(app.update(|cx| cx.windows().len()), 0);
    assert_eq!(app.update(|cx| menu_keys::press("cmd-r", cx)), ["Reload"]);
    assert_eq!(asked.count(), 1);
    assert!(app.update(|cx| menu_keys::choose("Reload", cx)));
    assert_eq!(asked.count(), 2);
    // With the app in front and no active window, as a menu-bar-only app is once its main
    // window is hidden.
    let mut stage = stage(&asked)?;
    stage.cx.deactivate_window();
    assert!(stage.cx.cx.update(|cx| cx.active_window()).is_none());
    assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    Ok(())
}

#[test]
fn an_app_whose_menu_has_cmd_r_keeps_it_and_reload_is_chosen_by_mouse() -> TestResult {
    let nested = MenuItem::Submenu {
        label: "More".into(),
        items: vec![cmd_r(false)],
    };
    let in_the_app_menu = MenuBar {
        app_items: vec![cmd_r(false)],
        menus: vec![],
    };
    for (menu, reaches_the_app) in [
        (bar(vec![cmd_r(false)]), true),
        (bar(vec![nested]), true),
        (in_the_app_menu, true),
        // It still shows the keys, so `Reload` must not.
        (bar(vec![cmd_r(true)]), false),
    ] {
        let asked = Asked::default();
        let mut stage = stage(&asked)?;
        declare(&mut stage, Some(menu));
        assert_eq!(labels(&mut stage), ["Refresh mail"]);
        assert_eq!(both_ways(&mut stage, &asked), [0, 1]);
        let selected = stage
            .calls_of(stage.running())
            .iter()
            .filter(|call| call.contains("MenuSelect"))
            .count();
        assert_eq!(selected, usize::from(reaches_the_app));
    }
    Ok(())
}

#[test]
fn another_shortcut_of_the_app_takes_nothing_from_reload() -> TestResult {
    let asked = Asked::default();
    let mut stage = stage(&asked)?;
    declare(
        &mut stage,
        Some(bar(vec![
            command(1, "t", vec![MenuModifier::Cmd], false),
            command(2, "r", vec![MenuModifier::Cmd, MenuModifier::Shift], false),
            command(3, "r", vec![MenuModifier::Cmd, MenuModifier::Alt], false),
            command(4, "r", vec![MenuModifier::Ctrl], false),
        ])),
    );
    assert_eq!(labels(&mut stage), ["Reload"]);
    assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    Ok(())
}

#[test]
fn a_menu_that_changes_takes_cmd_r_away_and_gives_it_back() -> TestResult {
    let asked = Asked::default();
    let mut stage = stage(&asked)?;
    let mut gives_back: Vec<Option<MenuBar>> = vec![None, Some(bar(vec![]))];
    gives_back.push(Some(bar(vec![command(
        2,
        "t",
        vec![MenuModifier::Cmd],
        false,
    )])));
    for without in gives_back {
        declare(&mut stage, Some(bar(vec![cmd_r(false)])));
        assert_eq!(labels(&mut stage), ["Refresh mail"]);
        assert_eq!(both_ways(&mut stage, &asked), [0, 1]);
        declare(&mut stage, without);
        assert_eq!(labels(&mut stage), ["Reload"]);
        assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    }
    // A load ends the bar of the app it replaces, as that of an error screen, which has none.
    declare(&mut stage, Some(bar(vec![cmd_r(false)])));
    stage.replace();
    stage.show();
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window", "Develop"]);
    assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    Ok(())
}

#[test]
fn the_rebuild_budget_counts_the_item_at_the_start_and_at_every_rebuild() -> TestResult {
    let rebuilt = |stage: &mut Stage| {
        stage.read_with(|surface, cx| surface.core.read(cx).menu_budget.rebuilt)
    };
    let defaults = app_menu::action_count(&app_menu::menus(""));
    let asked = Asked::default();
    let mut stage = stage(&asked)?;
    assert_eq!(rebuilt(&mut stage), defaults + 1);
    declare(&mut stage, Some(bar(vec![cmd_r(false)])));
    let declared = defaults + 2;
    assert_eq!(rebuilt(&mut stage), defaults + 1 + declared);
    // A budget that is spent restores the default bar for the last time, the menu with it.
    stage.update(|surface, _, cx| {
        surface.core.update(cx, |core, _| {
            core.menu_budget.rebuilt = RebuildBudget::CAP;
        });
    });
    declare(&mut stage, Some(bar(vec![])));
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window", "Develop"]);
    assert_eq!(rebuilt(&mut stage), RebuildBudget::CAP + defaults + 1);
    assert_eq!(both_ways(&mut stage, &asked), [1, 1]);
    Ok(())
}
