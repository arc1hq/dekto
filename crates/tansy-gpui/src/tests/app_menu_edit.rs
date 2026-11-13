//! The native Edit menu routed to the focused `TextInput`: each item runs the input's
//! own key path (same text, selection, clipboard, events and history as its key,
//! minus the key events), and the Surface registers an item's listener only while
//! the item applies, which is what the native menu's validation reads. Items are
//! dispatched as `AppKit` does, through the active window's focused path.
use super::{
    fixtures::*,
    typing::{Field, INPUT, labels},
    *,
};
use crate::app_menu::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui::{Action, EntityInputHandler};
use tansy_core::{InputEnter, InputStateRequest, Layer, ModalLayer, Multiline, Patch, PropsPatch};

/// Availability in menu order: Undo, Redo, Cut, Copy, Paste, Select All.
type Items = [bool; 6];

const NONE: Items = [false; 6];

const ALL: Items = [true; 6];

const ITEMS: [&dyn Action; 6] = [&Undo, &Redo, &Cut, &Copy, &Paste, &SelectAll];

/// Whether each Edit item is available, asked as the native menu's validation asks:
/// `App::is_action_available`, outside every window update, so it reaches the
/// active window's last drawn dispatch tree.
fn available(cx: &mut gpui::VisualTestContext) -> Items {
    cx.cx
        .update(|cx| ITEMS.map(|action| cx.is_action_available(action)))
}

/// Events that are key events.
fn key_events(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(
                event.kind,
                EventKind::KeyDown { .. } | EventKind::KeyUp { .. }
            )
        })
        .count()
}

fn without_keys(events: Vec<Event>) -> Vec<Event> {
    events
        .into_iter()
        .filter(|event| {
            !matches!(
                event.kind,
                EventKind::KeyDown { .. } | EventKind::KeyUp { .. }
            )
        })
        .collect()
}

/// The `change_text` events among `events`.
fn texts(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::ChangeText(_)))
        .count()
}

fn copied(field: &mut Field) -> Option<String> {
    field
        .cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

/// Makes `cx`'s window the active window, as `AppKit`'s main window is. GPUI's test
/// platform activates no window by itself, and `App::is_action_available` reads only
/// the active one.
fn activate(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

/// `typing::field` in the active window, with no events left over.
fn field(
    app: &mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut tansy_core::TextInputProps),
) -> Result<Field, Box<dyn Error>> {
    let mut field = super::typing::field(app, text, configure)?;
    activate(&mut field.cx);
    field.take_events();
    Ok(field)
}

/// Chooses an Edit item as `AppKit` does after validating it.
fn choose(field: &mut Field, action: impl Action) {
    field.cx.dispatch_action(action);
}

/// One field driven by keys and its twin driven by the menu, each in its own app so
/// their clipboards are separate. The apps must outlive the fields.
struct Twins {
    keys: Field,
    menu: Field,
}

fn twins(
    apps: &mut [TestAppContext; 2],
    text: &str,
    configure: impl Fn(&mut tansy_core::TextInputProps),
) -> Result<Twins, Box<dyn Error>> {
    let [key_app, menu_app] = apps;
    Ok(Twins {
        keys: field(key_app, text, &configure)?,
        menu: field(menu_app, text, &configure)?,
    })
}

fn apps() -> [TestAppContext; 2] {
    [TestAppContext::single(), TestAppContext::single()]
}

impl Twins {
    /// Sets both clipboards.
    fn clipboard(&mut self, text: &str) {
        self.keys.clipboard(text);
        self.menu.clipboard(text);
    }

    /// Runs one step on both: `keys` on one, `item` on the other.
    fn step(&mut self, keys: &str, item: impl Action) {
        self.keys.keys(keys);
        choose(&mut self.menu, item);
    }

    /// Applies `ops` to both, as one JS commit.
    fn commit(&mut self, ops: &[Op]) -> TestResult {
        for field in [&mut self.keys, &mut self.menu] {
            let entity = field.entity.clone();
            commit(&mut field.cx, &entity, ops.to_vec())?;
        }
        Ok(())
    }

    /// Drops the events of identical setup steps on both, after checking they match.
    fn set_up(&mut self) {
        assert_eq!(self.menu.state(), self.keys.state());
        assert_eq!(self.menu.take_events(), self.keys.take_events());
    }

    /// Asserts the key and menu paths reached the same text, selection, mark,
    /// revision and clipboard and posted the same events, the menu with no key event.
    /// Returns the menu's events.
    fn assert_same(&mut self) -> Vec<Event> {
        assert_eq!(self.menu.state(), self.keys.state());
        assert_eq!(copied(&mut self.menu), copied(&mut self.keys));
        let menu = self.menu.take_events();
        assert_eq!(key_events(&menu), 0, "a menu edit is not a key: {menu:?}");
        assert_eq!(menu, without_keys(self.keys.take_events()));
        menu
    }
}

#[test]
fn copy_with_a_selection_writes_the_clipboard_and_posts_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "hello 😀", |_| {})?;
    field.clipboard("sentinel");
    field.keys("cmd-a");
    field.take_events();
    choose(&mut field, Copy);
    assert_eq!(copied(&mut field).as_deref(), Some("hello 😀"));
    assert_eq!(field.text(), "hello 😀");
    assert_eq!(field.take_events(), []);
    Ok(())
}

#[test]
fn every_item_matches_its_key_and_posts_no_key_event() -> TestResult {
    let mut apps = apps();
    let mut twins = twins(&mut apps, "hello 😀", |_| {})?;
    twins.clipboard("sentinel");
    twins.step("cmd-a", SelectAll);
    assert_eq!(twins.menu.state().1, (0, "hello 😀".len()));
    twins.assert_same();
    twins.step("cmd-c", Copy);
    assert_eq!(copied(&mut twins.menu).as_deref(), Some("hello 😀"));
    twins.assert_same();
    twins.step("cmd-x", Cut);
    assert_eq!(twins.menu.text(), "");
    assert_eq!(texts(&twins.assert_same()), 1);
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.text(), "hello 😀");
    assert_eq!(texts(&twins.assert_same()), 1);
    twins.step("cmd-z", Undo);
    assert_eq!(twins.menu.text(), "");
    twins.assert_same();
    twins.step("cmd-z", Undo);
    assert_eq!(twins.menu.text(), "hello 😀");
    assert_eq!(twins.menu.state().1, (0, "hello 😀".len()));
    twins.assert_same();
    twins.step("cmd-shift-z", Redo);
    assert_eq!(twins.menu.text(), "");
    twins.assert_same();
    twins.step("cmd-shift-z", Redo);
    assert_eq!(twins.menu.text(), "hello 😀");
    twins.assert_same();
    Ok(())
}

#[test]
fn undo_and_redo_after_typing_match_the_keys() -> TestResult {
    let mut apps = apps();
    let mut twins = twins(&mut apps, "", |_| {})?;
    for field in [&mut twins.keys, &mut twins.menu] {
        field.type_text("a");
        field.type_text("😀");
        field.keys("tab shift-tab");
        field.type_text("b");
    }
    twins.set_up();
    twins.step("cmd-z", Undo);
    assert_eq!(twins.menu.text(), "a😀");
    twins.assert_same();
    twins.step("cmd-z", Undo);
    assert_eq!(twins.menu.text(), "");
    twins.assert_same();
    // An empty history is the key's no-op.
    twins.step("cmd-z", Undo);
    twins.assert_same();
    twins.step("cmd-shift-z", Redo);
    assert_eq!(twins.menu.text(), "a😀");
    twins.assert_same();
    twins.step("cmd-shift-z", Redo);
    assert_eq!(twins.menu.text(), "a😀b");
    twins.assert_same();
    Ok(())
}

#[test]
fn paste_inserts_bounded_text_and_ignores_an_over_budget_clipboard() -> TestResult {
    let mut apps = apps();
    let mut twins = twins(&mut apps, "", |props| props.max_length_utf16 = Some(12))?;
    twins.clipboard("a\r\nb\rc\nd\u{2028}e\u{2029}f");
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.text(), "a b c d e f");
    twins.assert_same();
    let before = twins.menu.state();
    // Over the input's length limit, then over the clipboard byte budget.
    twins.clipboard("😀");
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.state(), before);
    twins.assert_same();
    twins.clipboard(&"\r\n".repeat(tansy_core::MAX_TEXT_BYTES / 2 + 1));
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.state(), before);
    assert_eq!(twins.assert_same(), []);
    Ok(())
}

/// Counts the platform composition resets `field`'s surface runs; GPUI's test window
/// has no `AppKit` input context to reset.
fn count_resets(field: &mut Field) -> Rc<std::cell::Cell<u32>> {
    let resets = Rc::new(std::cell::Cell::new(0));
    let counted = resets.clone();
    field.handler(move |surface, _, _| {
        surface
            .session
            .set_reset(Some(Rc::new(move |_: &gpui::Window| {
                let discarded = counted.clone();
                Some(Box::new(move || discarded.set(discarded.get() + 1))
                    as crate::input_method::Discard)
            })));
    });
    resets
}

fn mark(field: &mut Field) {
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "かな", None, window, cx);
    });
    field.cx.run_until_parked();
}

#[test]
fn an_item_settles_marked_text_as_its_key_does() -> TestResult {
    let mut apps = apps();
    let mut twins = twins(&mut apps, "", |_| {})?;
    let mut resets = Vec::new();
    for field in [&mut twins.keys, &mut twins.menu] {
        field.type_text("base");
        resets.push(count_resets(field));
        mark(field);
        assert!(field.state().2.is_some());
    }
    let [key_resets, menu_resets] = &resets[..] else {
        unreachable!("one counter per twin");
    };
    let same = |twins: &mut Twins| -> u32 {
        twins.keys.cx.run_until_parked();
        twins.menu.cx.run_until_parked();
        twins.assert_same();
        assert_eq!(menu_resets.get(), key_resets.get());
        menu_resets.get()
    };
    twins.set_up();
    assert_eq!(same(&mut twins), 0);
    // Select All keeps the mark, so the composition goes on.
    twins.step("cmd-a", SelectAll);
    assert!(twins.menu.state().2.is_some());
    assert_eq!(same(&mut twins), 0);
    // Undo cancels the preedit without undoing the typing before it.
    twins.step("cmd-z", Undo);
    assert_eq!(twins.menu.text(), "base");
    assert_eq!(twins.menu.state().2, None);
    same(&mut twins);
    mark(&mut twins.keys);
    mark(&mut twins.menu);
    twins.set_up();
    // Paste replaces the mark and the session forgets its owner, as for the key.
    twins.clipboard("x");
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.text(), "basex");
    assert_eq!(twins.menu.state().2, None);
    same(&mut twins);
    for field in [&mut twins.keys, &mut twins.menu] {
        let owner = field.handler(|surface, _, _| surface.session.owner());
        assert_eq!(owner, None);
    }
    Ok(())
}

/// A text-only `set_input_state` reply against `expected`.
fn reply(expected: u64, text: &str) -> Result<Op, tansy_core::ValueError> {
    Ok(Op::SetInputState(InputStateRequest::new(
        id(INPUT),
        expected,
        Some(text.into()),
        None,
    )?))
}

#[test]
fn a_controlled_input_gets_the_revisions_and_replies_of_the_key_path() -> TestResult {
    let mut apps = apps();
    let mut twins = twins(&mut apps, "a", |props| {
        props.value = Some(std::mem::take(&mut props.default_value));
        props.change_text = false;
    })?;
    twins.clipboard("b\r\nc");
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.text(), "ab c");
    assert_eq!(labels(&twins.assert_same()), ["text:1"]);
    // A stale reply resyncs; a current one replaces, in both.
    twins.commit(&[reply(0, "stale")?])?;
    assert_eq!(twins.menu.text(), "ab c");
    twins.assert_same();
    twins.commit(&[reply(1, "AB C")?])?;
    assert_eq!(twins.menu.text(), "AB C");
    twins.assert_same();
    // JS's replacement is an undo barrier for the menu too.
    let before = twins.menu.state();
    twins.step("cmd-z", Undo);
    twins.step("cmd-shift-z", Redo);
    assert_eq!(twins.menu.state(), before);
    twins.assert_same();
    Ok(())
}

#[test]
fn a_multiline_input_matches_its_keys() -> TestResult {
    let mut apps = apps();
    let mut twins = twins(&mut apps, "one\ntwo\nthree", |props| {
        props.multiline = Multiline::new(InputEnter::Newline, 1, Some(4)).ok();
    })?;
    twins.step("cmd-a", SelectAll);
    twins.step("cmd-c", Copy);
    assert_eq!(copied(&mut twins.menu).as_deref(), Some("one\ntwo\nthree"));
    twins.step("cmd-x", Cut);
    assert_eq!(twins.menu.text(), "");
    twins.assert_same();
    twins.clipboard("x\r\ny");
    twins.step("cmd-v", Paste);
    assert_eq!(twins.menu.text(), "x\ny");
    twins.assert_same();
    twins.step("cmd-z", Undo);
    assert_eq!(twins.menu.text(), "");
    twins.assert_same();
    Ok(())
}

/// A window whose Surface holds GPUI focus, with `ops` committed and `keys` pressed.
fn window(
    app: &mut TestAppContext,
    ops: Vec<Op>,
    keys: &str,
) -> Result<(gpui::Entity<Surface>, gpui::VisualTestContext), Box<dyn Error>> {
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut cx = cx.clone();
    activate(&mut cx);
    commit(&mut cx, &entity, ops)?;
    if !keys.is_empty() {
        cx.simulate_keystrokes(keys);
    }
    Ok((entity, cx))
}

#[test]
fn no_item_is_available_with_nothing_or_a_pressable_focused() -> TestResult {
    let mut app = TestAppContext::single();
    let pressable = Props {
        focusable: true,
        ..pressable(sized(100.0, 40.0))
    };
    let (entity, mut cx) = window(&mut app, vec![view(INPUT, pressable), append(0, INPUT)], "")?;
    assert_eq!(available(&mut cx), NONE);
    cx.simulate_keystrokes("tab");
    let focused = cx.update(|_, cx| entity.read(cx).renderer.focus_state().0);
    assert_eq!(focused, Some(id(INPUT)));
    assert_eq!(available(&mut cx), NONE);
    Ok(())
}

const MODAL: u64 = 65_538;

fn modal(open: bool) -> Props {
    Props {
        view: Layer::Modal(ModalLayer {
            open,
            ..ModalLayer::default()
        })
        .into(),
        ..Props::default()
    }
}

#[test]
fn no_item_is_available_for_an_input_in_a_closed_modal() -> TestResult {
    let mut app = TestAppContext::single();
    let mut input = tansy_core::TextInputProps::default();
    *input.props.style = sized(200.0, 30.0);
    input.default_value = "inside".into();
    let (entity, mut cx) = window(
        &mut app,
        vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(input)),
            },
            view(MODAL, modal(true)),
            append(MODAL, INPUT),
            append(0, MODAL),
        ],
        "",
    )?;
    // The open modal's initial focus is its input.
    assert_eq!(available(&mut cx), [true, true, false, false, true, true]);
    commit(
        &mut cx,
        &entity,
        vec![Op::Patch {
            id: id(MODAL),
            props: PropsPatch {
                view: Patch::Set(Layer::Modal(ModalLayer {
                    open: false,
                    ..ModalLayer::default()
                }))
                .into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(available(&mut cx), NONE);
    Ok(())
}

#[test]
fn copy_and_cut_need_a_non_empty_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "hello", |_| {})?;
    field.keys("end");
    assert_eq!(field.state().1, (5, 5));
    assert_eq!(
        available(&mut field.cx),
        [true, true, false, false, true, true]
    );
    field.keys("shift-left");
    assert_eq!(available(&mut field.cx), ALL);
    field.keys("right");
    assert_eq!(
        available(&mut field.cx),
        [true, true, false, false, true, true]
    );
    Ok(())
}

#[test]
fn a_read_only_input_offers_only_copy_and_select_all() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "read only", |props| props.editable = false)?;
    field.keys("end");
    assert_eq!(
        available(&mut field.cx),
        [false, false, false, false, false, true]
    );
    choose(&mut field, SelectAll);
    assert_eq!(
        available(&mut field.cx),
        [false, false, false, true, false, true]
    );
    choose(&mut field, Copy);
    assert_eq!(copied(&mut field).as_deref(), Some("read only"));
    Ok(())
}

#[test]
fn availability_follows_a_focus_change_in_the_next_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "hello", |_| {})?;
    field.keys("cmd-a");
    assert_eq!(available(&mut field.cx), ALL);
    // Tab moves focus to the view after the input; that key's frame drops every item.
    field.keys("tab");
    assert_eq!(field.focused(), None);
    assert_eq!(available(&mut field.cx), NONE);
    field.keys("shift-tab");
    assert_eq!(field.focused(), Some(id(INPUT)));
    assert_eq!(available(&mut field.cx), ALL);
    // Validation reads the last drawn frame: a blur inside one update shows only once
    // the window has drawn again.
    let entity = field.entity.clone();
    let during = field.cx.update(|window, cx| {
        let blurred = entity.update(cx, |surface, cx| {
            surface.apply(
                batch(vec![Op::Patch {
                    id: id(INPUT),
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    },
                }]),
                cx,
            )
        });
        // The window is leased here, so ask it directly, as `App` would.
        let items = ITEMS.map(|action| window.is_action_available(action, cx));
        (blurred, items)
    });
    assert_eq!(during.0, Ok(()));
    assert_eq!(during.1, ALL);
    assert_eq!(available(&mut field.cx), NONE);
    Ok(())
}

/// An item offered by the last frame runs against the tree as it is when chosen. If
/// its input has gone since, nothing happens: no edit, no clipboard write, no event.
#[test]
fn a_stale_item_runs_nothing_once_its_input_is_destroyed() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "hello", |_| {})?;
    field.keys("cmd-a");
    field.clipboard("sentinel");
    field.take_events();
    let entity = field.entity.clone();
    for item in [
        Box::new(Cut) as Box<dyn Action>,
        Box::new(Copy),
        Box::new(Paste),
        Box::new(Undo),
        Box::new(SelectAll),
    ] {
        let offered = field
            .cx
            .cx
            .update(|cx| cx.is_action_available(item.as_ref()));
        assert!(offered, "{} is offered before the destroy", item.name());
    }
    let destroyed = field.cx.update(|window, cx| {
        // Chosen first, so it runs after the destroy but before the next frame.
        window.dispatch_action(Cut.boxed_clone(), cx);
        window.dispatch_action(Copy.boxed_clone(), cx);
        window.dispatch_action(Paste.boxed_clone(), cx);
        window.dispatch_action(SelectAll.boxed_clone(), cx);
        entity.update(cx, |surface, cx| {
            surface.apply(
                batch(vec![
                    Op::Remove {
                        parent: id(0),
                        child: id(INPUT),
                    },
                    Op::Destroy { id: id(INPUT) },
                ]),
                cx,
            )
        })
    });
    assert_eq!(destroyed, Ok(()));
    field.cx.run_until_parked();
    assert_eq!(copied(&mut field).as_deref(), Some("sentinel"));
    let changes = field
        .take_events()
        .into_iter()
        .filter(|event| matches!(event.kind, EventKind::ChangeText(_)))
        .count();
    assert_eq!(changes, 0);
    assert_eq!(available(&mut field.cx), NONE);
    Ok(())
}

#[test]
fn sheets_withdraw_edit_close_and_about_but_keep_quit_hide_and_window_effects() -> TestResult {
    use crate::app_menu::{self, About, CloseWindow, Hide, Minimize, Quit, Recorded, Zoom};
    let mut app = TestAppContext::single();
    let effects = Rc::new(Recorded::default());
    app.update(|cx| app_menu::install(cx, "Notes", effects.clone()))?;
    let mut field = field(&mut app, "hello", |_| {})?;
    let window = field.cx.update(|window, _| window.window_handle());
    let controller = app.update(|cx| {
        crate::prompt::Controller::install(
            cx,
            window
                .downcast::<Surface>()
                .unwrap_or_else(|| unreachable!("Surface window")),
            id(0),
            crate::prompt::native(),
            Rc::new(|_, _| {}),
        )
    });
    field.keys("cmd-a");
    assert_eq!(available(&mut field.cx), ALL);
    field.cx.update(|window, _| window.refresh());
    field.cx.run_until_parked();
    assert!(app.update(|cx| cx.is_action_available(&About)));
    field.cx.dispatch_action(About);
    field.cx.run_until_parked();
    assert_eq!(
        app.pending_prompt(),
        Some(("Notes".into(), "Built with Tansy".into()))
    );
    for about in [true, false] {
        assert_eq!(available(&mut field.cx), NONE);
        app.update(|cx| {
            assert!(!cx.is_action_available(&About));
            assert!(!cx.is_action_available(&CloseWindow));
            for action in [&Quit as &dyn Action, &Hide, &Minimize, &Zoom] {
                assert!(cx.is_action_available(action));
            }
        });
        field.cx.dispatch_action(Cut);
        assert_eq!(field.text(), "hello");
        field.cx.dispatch_action(Minimize);
        field.cx.dispatch_action(Zoom);
        app.simulate_prompt_answer(if about { "OK" } else { "Keep" });
        field.cx.run_until_parked();
        assert_eq!(available(&mut field.cx), ALL);
        assert!(app.update(|cx| cx.is_action_available(&About)));
        if about {
            app.update(|cx| controller.open(super::alert::menu_request(), cx));
            field.cx.run_until_parked();
        }
    }
    assert_eq!(effects.minimizes.get(), 2);
    assert_eq!(effects.zooms.get(), 2);
    Ok(())
}
