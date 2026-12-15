//! The native default menu bar: its structure, its label-only shortcuts, and the
//! app-level Quit and Hide items, all through GPUI's test platform and the
//! `PlatformEffects` seam (the test platform cannot hide).
use super::{
    fixtures::*,
    typing::{field, labels},
    *,
};
use crate::app_menu::{self, MenuError, PlatformEffects, Recorded, Shortcut};
use crate::headless::{Headless, MenuEffects};
use crate::session::Submissions;
use gpui::{Action, OsAction, OwnedMenu, OwnedMenuItem, SystemMenuType};

fn recorder() -> Rc<Recorded> {
    Rc::new(Recorded::default())
}

fn install(cx: &mut TestAppContext, app_name: &str, effects: Rc<Recorded>) -> TestResult {
    cx.update(|cx| app_menu::install(cx, app_name, effects))?;
    Ok(())
}

fn os_action(action: OsAction) -> &'static str {
    match action {
        OsAction::Cut => "cut",
        OsAction::Copy => "copy",
        OsAction::Paste => "paste",
        OsAction::SelectAll => "select_all",
        OsAction::Undo => "undo",
        OsAction::Redo => "redo",
    }
}

/// One line per menu and item; checked or disabled items are marked.
fn outline(menus: &[OwnedMenu]) -> Vec<String> {
    let mut lines = Vec::new();
    for menu in menus {
        lines.push(format!(
            "{}{}",
            menu.name,
            if menu.disabled { " !" } else { "" }
        ));
        for item in &menu.items {
            lines.push(match item {
                OwnedMenuItem::Separator => "  ---".into(),
                OwnedMenuItem::Submenu(submenu) => format!("  {} >", submenu.name),
                OwnedMenuItem::SystemMenu(system) => match system.menu_type {
                    SystemMenuType::Services => format!("  {} > services", system.name),
                },
                OwnedMenuItem::Action {
                    name,
                    action,
                    os_action: os,
                    checked,
                    disabled,
                } => format!(
                    "  {name} = {}{}{}{}",
                    action.name(),
                    os.map(|os| format!(" [{}]", os_action(os)))
                        .unwrap_or_default(),
                    if *checked { " checked" } else { "" },
                    if *disabled { " disabled" } else { "" },
                ),
            });
        }
    }
    lines
}

#[test]
fn default_menu_bar_has_the_standard_menus_items_and_separators() -> TestResult {
    let mut cx = TestAppContext::single();
    install(&mut cx, "Notes", recorder())?;
    let menus = cx.update(|cx| cx.get_menus()).unwrap_or_default();
    assert_eq!(
        outline(&menus),
        [
            "Notes",
            "  About Notes = dekto::About",
            "  ---",
            "  Services > services",
            "  ---",
            "  Hide Notes = dekto::Hide",
            "  Hide Others = dekto::HideOthers",
            "  Show All = dekto::ShowAll",
            "  ---",
            "  Quit Notes = dekto::Quit",
            "Edit",
            "  Undo = dekto::Undo [undo]",
            "  Redo = dekto::Redo [redo]",
            "  ---",
            "  Cut = dekto::Cut [cut]",
            "  Copy = dekto::Copy [copy]",
            "  Paste = dekto::Paste [paste]",
            "  Select All = dekto::SelectAll [select_all]",
            "Window",
            "  Minimize = dekto::Minimize",
            "  Zoom = dekto::Zoom",
            "  ---",
            "  Close Window = dekto::CloseWindow",
        ]
    );
    Ok(())
}

#[test]
fn every_default_shortcut_loads_as_a_label_only_binding() -> TestResult {
    let mut cx = TestAppContext::single();
    install(&mut cx, "Dekto", recorder())?;
    let label = gpui::KeyBindingContextPredicate::parse(app_menu::LABEL_CONTEXT)?;
    let bindings = cx.update(|cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap
            .bindings()
            .map(|binding| {
                let keys: Vec<_> = binding
                    .keystrokes()
                    .iter()
                    .map(|keystroke| keystroke.unparse(gpui::OperatingSystem::Mac))
                    .collect();
                let predicate = binding.predicate().map(|predicate| *predicate == label);
                (binding.action().name(), keys.join(" "), predicate)
            })
            .collect::<Vec<_>>()
    });
    let expected = [
        ("dekto::Hide", "cmd-h"),
        ("dekto::HideOthers", "alt-cmd-h"),
        ("dekto::Quit", "cmd-q"),
        ("dekto::Undo", "cmd-z"),
        ("dekto::Redo", "cmd-shift-z"),
        ("dekto::Cut", "cmd-x"),
        ("dekto::Copy", "cmd-c"),
        ("dekto::Paste", "cmd-v"),
        ("dekto::SelectAll", "cmd-a"),
        ("dekto::Minimize", "cmd-m"),
        ("dekto::CloseWindow", "cmd-w"),
    ]
    .map(|(action, keys)| (action, keys.to_owned(), Some(true)));
    assert_eq!(bindings, expected);
    Ok(())
}

#[test]
fn a_shortcut_that_fails_to_load_is_a_typed_error_and_installs_nothing() {
    let cx = TestAppContext::single();
    let effects = recorder();
    let result = cx.update(|cx| {
        app_menu::install_shortcuts(
            cx,
            "Dekto",
            effects,
            vec![
                Shortcut {
                    keys: "cmd-q",
                    action: Box::new(app_menu::Quit),
                },
                Shortcut {
                    keys: "cmd-bogus-h",
                    action: Box::new(app_menu::Hide),
                },
            ],
        )
    });
    let error = MenuError::Shortcut {
        action: "dekto::Hide",
        keys: "cmd-bogus-h",
        keystroke: "cmd-bogus-h".into(),
    };
    assert_eq!(result, Err(error.clone()));
    assert!(matches!(RunError::from(error), RunError::Menu(_)));
    cx.update(|cx| {
        assert_eq!(cx.get_menus().map(|menus| menus.len()), Some(0));
        assert_eq!(cx.key_bindings().borrow().bindings().len(), 0);
        assert!(!cx.is_action_available(&app_menu::Quit));
        assert!(!cx.is_action_available(&app_menu::Hide));
    });
}

/// A focused, pressable 100 x 40 view, so a key has a JS target.
fn focused_pressable(events: Rc<RefCell<Vec<Event>>>) -> Result<Headless, Box<dyn Error>> {
    let mut native = Headless::with_events(move |event| events.borrow_mut().push(event))?;
    let props = Props {
        focusable: true.into(),
        ..pressable(sized(100.0, 40.0))
    };
    native
        .handle()
        .submit(batch(vec![view(65_536, props), append(0, 65_536)]))?;
    native.apply_next()?;
    native.render_pass();
    native.key("tab", dekto_core::Modifiers::default(), true, false);
    native.key("tab", dekto_core::Modifiers::default(), false, false);
    Ok(native)
}

/// The label-only proof: a menu shortcut never matches at key time, so JS still gets
/// `key_down` and no menu effect runs. Without the label predicate, ⌘Q would match
/// the binding, run the global Quit listener and stop the key before JS saw it.
#[test]
fn menu_shortcuts_on_a_focused_pressable_reach_js_and_run_no_effect() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut native = focused_pressable(events.clone())?;
    assert_eq!(labels(&events.borrow()), ["focus:65536"]);
    events.borrow_mut().clear();
    let command = dekto_core::Modifiers {
        platform: true,
        ..dekto_core::Modifiers::default()
    };
    let option_command = dekto_core::Modifiers {
        alt: true,
        ..command
    };
    for (key, modifiers) in [
        ("q", command),
        ("h", command),
        ("h", option_command),
        ("m", command),
        ("w", command),
    ] {
        native.key(key, modifiers, true, false);
        native.key(key, modifiers, false, false);
        let posted = std::mem::take(&mut *events.borrow_mut());
        assert_eq!(
            labels(&posted),
            [format!("down:{key}"), format!("up:{key}")]
        );
        assert!(posted.iter().all(|event| event.node == id(65_536)));
    }
    assert_eq!(native.menu_effects(), MenuEffects::default());
    Ok(())
}

/// ⌘C and ⌘X on a focused input still run the input's own key path, after JS's
/// `key_down`. Copy and Cut listeners are registered, as a later stage's menu items
/// will be, so a binding that matched at key time would run them and stop the key.
#[test]
fn clipboard_shortcuts_on_a_focused_input_still_take_the_key_path() -> TestResult {
    let mut app = TestAppContext::single();
    let effects = recorder();
    install(&mut app, "Dekto", effects.clone())?;
    let menu_edits = Rc::new(std::cell::Cell::new(0));
    app.update(|cx| {
        let copies = menu_edits.clone();
        cx.on_action(move |_: &app_menu::Copy, _| copies.set(copies.get() + 1));
        let cuts = menu_edits.clone();
        cx.on_action(move |_: &app_menu::Cut, _| cuts.set(cuts.get() + 1));
    });
    let mut field = field(&mut app, "hello", |_| {})?;
    field.keys("cmd-a");
    field.take_events();
    field.keys("cmd-c");
    assert_eq!(labels(&field.take_events()), ["down:c"]);
    let copied = field
        .cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("hello"));
    field.keys("cmd-x");
    assert_eq!(labels(&field.take_events()), ["down:x", "text:2"]);
    assert_eq!(field.text(), "");
    assert_eq!(menu_edits.get(), 0);
    assert_eq!(effects.counts(), MenuEffects::default());
    Ok(())
}

/// A window whose Surface holds focus but no Dekto node is focused.
fn unfocused_window(app: &mut TestAppContext) -> gpui::VisualTestContext {
    let (_, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.clone()
}

#[test]
fn app_items_dispatch_to_their_effect_exactly_once() -> TestResult {
    let mut app = TestAppContext::single();
    let effects = recorder();
    install(&mut app, "Dekto", effects.clone())?;
    let mut cx = unfocused_window(&mut app);
    cx.dispatch_action(app_menu::Quit);
    let quit = MenuEffects {
        quit: 1,
        ..MenuEffects::default()
    };
    assert_eq!(effects.counts(), quit);
    cx.dispatch_action(app_menu::Hide);
    let hidden = MenuEffects { hide: 1, ..quit };
    assert_eq!(effects.counts(), hidden);
    cx.dispatch_action(app_menu::HideOthers);
    let others = MenuEffects {
        hide_others: 1,
        ..hidden
    };
    assert_eq!(effects.counts(), others);
    cx.dispatch_action(app_menu::ShowAll);
    assert_eq!(
        effects.counts(),
        MenuEffects {
            show_all: 1,
            ..others
        }
    );
    Ok(())
}

#[test]
fn app_items_are_available_with_nothing_focused_and_without_a_window() -> TestResult {
    let mut app = TestAppContext::single();
    install(&mut app, "Dekto", recorder())?;
    let available = |cx: &mut gpui::App| {
        [
            &app_menu::Quit as &dyn Action,
            &app_menu::Hide,
            &app_menu::HideOthers,
            &app_menu::ShowAll,
            &app_menu::Copy,
            &app_menu::Paste,
            &app_menu::Minimize,
            &app_menu::CloseWindow,
        ]
        .map(|action| cx.is_action_available(action))
    };
    // With no window there are no window or Edit listeners.
    let expected = [true, true, true, true, false, false, false, false];
    assert_eq!(app.update(available), expected);
    let mut cx = unfocused_window(&mut app);
    cx.update(|window, _| {
        window.activate_window();
        window.refresh();
    });
    cx.run_until_parked();
    assert_eq!(
        cx.cx.update(available),
        [true, true, true, true, false, false, true, true]
    );
    Ok(())
}

/// Stands in for `AppKit`: `terminate:` ends in `applicationWillTerminate:`, which runs
/// `App::shutdown` (`gpui_macos/platform.rs:1395-1403`). GPUI's test platform `quit` is
/// a no-op, so the production `cx.quit()` cannot be followed here.
struct Terminate(Recorded);

impl PlatformEffects for Terminate {
    fn minimize(&self, window: &gpui::Window) {
        self.0.minimize(window);
    }

    fn zoom(&self, window: &gpui::Window) {
        self.0.zoom(window);
    }

    fn quit(&self, cx: &mut gpui::App) {
        self.0.quit(cx);
        cx.shutdown();
    }

    fn activate(&self, cx: &mut gpui::App) {
        self.0.activate(cx);
    }

    fn hide(&self, cx: &mut gpui::App) {
        self.0.hide(cx);
    }

    fn hide_others(&self, cx: &mut gpui::App) {
        self.0.hide_others(cx);
    }

    fn show_all(&self, cx: &mut gpui::App) {
        self.0.show_all(cx);
    }
}

/// Quit takes the existing `on_app_quit` teardown, which closes transport first, so a
/// JS thread blocked in `submit_blocking` on a full queue is released, and the
/// listener itself never waits on JS.
#[test]
fn quit_runs_the_existing_teardown_and_releases_a_blocked_submitter() -> TestResult {
    let cx = TestAppContext::single();
    let (commands, receiver) = async_channel::bounded(1);
    let (quit, _quit_receiver) = async_channel::bounded(1);
    let handle = Handle::new(
        commands,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    handle.submit(batch(vec![]))?;
    let blocked = std::thread::spawn({
        let handle = handle.clone();
        move || handle.submit_blocking(batch(vec![]))
    });
    let teardowns = Rc::new(std::cell::Cell::new(0));
    let observed = teardowns.clone();
    let effects = Rc::new(Terminate(Recorded::default()));
    cx.update(|cx| {
        crate::application::install_shutdown(
            cx,
            Submissions::of(receiver),
            Rc::new(RefCell::new(Ok(()))),
            Box::new(move |result| {
                assert!(result.is_ok());
                observed.set(observed.get() + 1);
            }),
        );
        app_menu::install(cx, "Dekto", effects.clone())
    })?;
    cx.update(|cx| cx.dispatch_action(&app_menu::Quit));
    assert_eq!(teardowns.get(), 1);
    assert_eq!(effects.0.counts().quit, 1);
    let released = blocked.join().expect("the submitter thread does not panic");
    assert!(matches!(released, Err(crate::SubmitError::Closed(_))));
    Ok(())
}

#[test]
fn window_items_call_the_seam_and_close_through_the_existing_exit() -> TestResult {
    let mut app = TestAppContext::single();
    let effects = recorder();
    install(&mut app, "Notes", effects.clone())?;
    let mut cx = unfocused_window(&mut app);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let count = Rc::new(std::cell::Cell::new(0));
    let recorded = count.clone();
    let exit = crate::application::Exit::new(Rc::new(move |_| recorded.set(recorded.get() + 1)));
    let (_, receiver) = async_channel::bounded(1);
    let main = cx.update(|window, _| window.window_handle().window_id());
    app.update(|cx| {
        crate::application::close_on_window_exit(cx, main, Submissions::of(receiver), exit);
    });
    cx.dispatch_action(app_menu::Minimize);
    cx.dispatch_action(app_menu::Zoom);
    assert_eq!(effects.minimizes.get(), 1);
    assert_eq!(effects.zooms.get(), 1);
    cx.dispatch_action(app_menu::CloseWindow);
    app.run_until_parked();
    assert_eq!(count.get(), 1);
    assert_eq!(app.update(|cx| cx.windows().len()), 0);
    Ok(())
}
