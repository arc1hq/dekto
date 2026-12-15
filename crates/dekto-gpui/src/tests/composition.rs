//! Input-method composition across focus changes, clicks during composition, text keys
//! on pressable inputs, the marked-text underline and the default I-beam.
//!
//! The platform reset is replaced by a recording hook, and the moves that end a
//! composition are dispatched without parking the executor, so a test sees the reset
//! requested and pending, then runs it with `run_until_parked`.
use super::{
    fixtures::*,
    support::{Events, TestWindow, test_window_harness},
    *,
};
use dekto_core::{
    Color, Cursor, Focusable, InputEnter, Multiline, Overlay, Patch, PropsPatch, TextInputProps,
};
use gpui::{EntityInputHandler, Keystroke, PlatformInput};
use std::cell::Cell;

const A: u64 = 65_536;
const B: u64 = 65_537;
const OTHER: u64 = 65_538;

/// Text, UTF-8 selection (anchor, head) and UTF-8 mark of one input.
type State = (String, (usize, usize), Option<(usize, usize)>);

struct Pair {
    base: TestWindow,
    /// Resets the platform hook prepared: a requested reset is prepared when its task
    /// runs, so before parking a request shows only as `resetting`.
    prepared: Rc<Cell<u32>>,
    /// Prepared resets that ran.
    discarded: Rc<Cell<u32>>,
}

test_window_harness!(Pair);

fn input(configure: impl FnOnce(&mut TextInputProps)) -> Kind {
    let mut props = TextInputProps::default();
    *props.props.style = sized(200.0, 30.0);
    props.change_text = true;
    props.submit = true;
    configure(&mut props);
    Kind::TextInput(Box::new(props))
}

/// Inputs A and B (200×30 each, B configured by `configure_b`) and a focusable view,
/// with A focused by Tab, drawn, and the events so far cleared.
fn pair_with(
    app: &mut TestAppContext,
    configure_a: impl FnOnce(&mut TextInputProps),
    configure_b: impl FnOnce(&mut TextInputProps),
) -> Result<Pair, Box<dyn Error>> {
    let events: Events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let prepared = Rc::new(Cell::new(0));
    let discarded = Rc::new(Cell::new(0));
    let (hook_prepared, hook_discarded) = (prepared.clone(), discarded.clone());
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        let callbacks = Callbacks {
            event: Box::new(move |event| emitted.borrow_mut().push(event)),
            retired: Box::new(|_| {}),
            error: Box::new(|error| unreachable!("valid composition fixture: {error}")),
            diagnostic: Box::new(|diagnostic| unreachable!("fixed fixture: {diagnostic}")),
            alert: Box::new(|_, _| unreachable!("fixture submits no alerts")),
            quit: crate::QuitQuestions::unheard(),
        };
        let mut surface = surface(Rc::from(callbacks.event), window, cx);
        surface
            .session
            .set_reset(Some(Rc::new(move |_: &gpui::Window| {
                hook_prepared.set(hook_prepared.get() + 1);
                let discarded = hook_discarded.clone();
                Some(Box::new(move || discarded.set(discarded.get() + 1))
                    as crate::input_method::Discard)
            })));
        surface
    });
    let mut pair = Pair {
        base: TestWindow::from_parts(entity, cx.clone(), events),
        prepared,
        discarded,
    };
    pair.commit(vec![
        Op::Create {
            id: id(A),
            kind: input(configure_a),
        },
        append(0, A),
        Op::Create {
            id: id(B),
            kind: input(configure_b),
        },
        append(0, B),
        view(
            OTHER,
            Props {
                focusable: true.into(),
                style: (sized(100.0, 40.0)).into(),
                ..Props::default()
            },
        ),
        append(0, OTHER),
    ])?;
    pair.cx.simulate_keystrokes("tab");
    assert_eq!(pair.focused(), Some(id(A)));
    pair.draw();
    pair.take_events();
    Ok(pair)
}

fn pair(app: &mut TestAppContext) -> Result<Pair, Box<dyn Error>> {
    pair_with(app, |_| {}, |_| {})
}

impl Pair {
    fn focused(&mut self) -> Option<NodeId> {
        self.read_with(|surface, cx| surface.renderer.focused_input(surface.tree(cx)))
    }

    /// The input method sets marked text over the mark (or the selection).
    fn mark(&mut self, text: &str) {
        let caret = text.encode_utf16().count();
        self.handler(|surface, window, cx| {
            surface.replace_and_mark_text_in_range(None, text, Some(caret..caret), window, cx);
        });
    }

    /// The input method commits text over the mark (or the selection).
    fn insert(&mut self, text: &str) {
        self.handler(|surface, window, cx| surface.replace_text_in_range(None, text, window, cx));
    }

    /// Every mutating input-method callback once, as a late session would send them.
    fn late_callbacks(&mut self) {
        self.handler(|surface, window, cx| {
            surface.replace_and_mark_text_in_range(None, "にほんご", None, window, cx);
            surface.replace_text_in_range(None, "日本", window, cx);
            surface.unmark_text(window, cx);
        });
    }

    fn state(&mut self, node: u64) -> Option<State> {
        self.read_with(|surface, cx| {
            let edit = surface.tree(cx).edit_state(id(node))?;
            let selection = edit.selection();
            Some((
                edit.text().to_owned(),
                (selection.anchor.0, selection.head.0),
                edit.marked_range()
                    .map(|range| (range.start.0, range.end.0)),
            ))
        })
    }

    fn resetting(&mut self) -> bool {
        self.read(|surface| surface.session.resetting())
    }

    /// A key-down and key-up without parking, so a requested reset stays pending.
    fn key_unparked(&mut self, key: &'static str) -> Result<(), Box<dyn Error>> {
        let keystroke = Keystroke::parse(key).map_err(|error| error.to_string())?;
        self.cx.update(|window, cx| {
            window.dispatch_keystroke(keystroke.clone(), cx);
            window.dispatch_event(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
        });
        Ok(())
    }

    /// A primary press-down without parking.
    fn press_unparked(&mut self, position: gpui::Point<gpui::Pixels>) {
        self.cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        });
    }

    /// A point inside `node`'s painted box, `dx` from its left edge.
    fn inside(&mut self, node: u64, dx: f32) -> Result<gpui::Point<gpui::Pixels>, Box<dyn Error>> {
        let bounds = self.painted(node).ok_or("node not painted")?;
        Ok(point(bounds.origin.x + px(dx), bounds.origin.y + px(15.0)))
    }

    /// `(node, composing)` of every `change_text` so far, consuming all events.
    fn take_marks(&mut self) -> Vec<(u64, bool)> {
        self.take_events()
            .into_iter()
            .filter_map(|event| match &event.kind {
                EventKind::ChangeText(change) => {
                    Some((event.node.get(), change.composing().is_some()))
                }
                _ => None,
            })
            .collect()
    }

    /// The underline and clip the input's latest paint drew, if it was painted.
    fn painted_mark(
        &mut self,
        node: u64,
    ) -> Option<(Option<Bounds<gpui::Pixels>>, Bounds<gpui::Pixels>)> {
        self.read(|surface| {
            let painted = surface.renderer.painted_input(id(node))?;
            Some((painted.underline, painted.clip))
        })
    }
}

/// `にほn` is 7 UTF-8 bytes.
const COMPOSED: &str = "にほn";

#[test]
fn tab_mid_composition_commits_in_the_old_input_and_gates_the_new_one() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.mark(COMPOSED);
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), Some((0, 7)))));
    pair.take_events();
    pair.key_unparked("tab")?;
    assert_eq!(pair.focused(), Some(id(B)));
    // A keeps its text as plain text and says so; the platform reset is requested.
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
    assert_eq!(pair.take_marks(), [(A, false)]);
    assert_eq!((pair.prepared.get(), pair.discarded.get()), (0, 0));
    assert!(pair.resetting());
    // Until the reset has run, the old session's callbacks reach no input.
    pair.late_callbacks();
    assert_eq!(pair.state(B), Some((String::new(), (0, 0), None)));
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
    assert!(pair.take_marks().is_empty());
    pair.cx.run_until_parked();
    assert_eq!((pair.prepared.get(), pair.discarded.get()), (1, 1));
    assert!(!pair.resetting());
    // B then composes fresh, and later plain commits go to B normally.
    pair.mark("g");
    assert_eq!(pair.state(B), Some(("g".into(), (1, 1), Some((0, 1)))));
    pair.insert("ご");
    pair.insert("!");
    assert_eq!(pair.state(B), Some(("ご!".into(), (4, 4), None)));
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
    assert_eq!(
        pair.prepared.get(),
        1,
        "B's own commit ended its composition"
    );
    Ok(())
}

/// HUE-1: a press on a keyboard-only button settles the composition, as every press
/// outside the mark does, though the input keeps the focus; so `onPress` reads the text.
#[test]
fn a_press_on_a_keyboard_only_button_commits_the_mark_and_keeps_the_focus() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.commit(vec![patch(
        OTHER,
        PropsPatch {
            focusable: Patch::Set(Focusable::Keyboard),
            press: Patch::Set(true),
            ..PropsPatch::default()
        },
    )])?;
    pair.mark(COMPOSED);
    pair.take_events();
    let button = pair.inside(OTHER, 50.0)?;
    pair.cx.simulate_click(button, Modifiers::default());
    assert_eq!(pair.focused(), Some(id(A)));
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
    let events = pair.take_events();
    assert!(
        matches!(
            &events[..],
            [
                Event { kind: EventKind::ChangeText(change), .. },
                Event { kind: EventKind::Press, .. },
            ] if change.composing().is_none()
        ),
        "{events:?}"
    );
    assert_eq!((pair.prepared.get(), pair.discarded.get()), (1, 1));
    Ok(())
}

/// A commit that ends A's composition, applied mid-composition, then Tab to B.
fn commit_ends_composition(ops: Vec<Op>, survives: bool) -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.mark(COMPOSED);
    pair.take_events();
    pair.commit(ops)?;
    assert_eq!(pair.focused(), None);
    assert_eq!((pair.prepared.get(), pair.discarded.get()), (0, 0));
    assert!(pair.resetting());
    if survives {
        assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
        let events = pair.take_events();
        assert_eq!(kinds(&events), ["blur", "text"]);
        assert!(events.iter().all(|event| event.node == id(A)));
        let EventKind::ChangeText(change) = &events.get(1).ok_or("missing final snapshot")?.kind
        else {
            return Err("expected final text snapshot".into());
        };
        assert_eq!(change.text(), COMPOSED);
        assert_eq!(change.composing(), None);
    } else {
        assert_eq!(pair.state(A), None);
        assert!(pair.take_marks().is_empty());
    }
    // Focus reaches B while the reset is still pending: B receives nothing.
    pair.key_unparked("tab")?;
    assert_eq!(pair.focused(), Some(id(B)));
    pair.late_callbacks();
    assert_eq!(pair.state(B), Some((String::new(), (0, 0), None)));
    pair.cx.run_until_parked();
    assert!(!pair.resetting());
    pair.mark("g");
    assert_eq!(pair.state(B), Some(("g".into(), (1, 1), Some((0, 1)))));
    assert_eq!(pair.prepared.get(), 1);
    Ok(())
}

fn patch_a(props: PropsPatch) -> Vec<Op> {
    vec![Op::Patch { id: id(A), props }]
}

#[test]
fn destroying_the_composing_input_ends_the_session() -> TestResult {
    commit_ends_composition(
        vec![
            Op::Remove {
                parent: id(0),
                child: id(A),
            },
            Op::Destroy { id: id(A) },
        ],
        false,
    )
}

#[test]
fn hiding_the_composing_input_commits_and_ends_the_session() -> TestResult {
    commit_ends_composition(
        patch_a(PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        }),
        true,
    )
}

#[test]
fn programmatic_focus_loss_commits_and_ends_the_session() -> TestResult {
    // JS takes focus away with `focusable`; a `focus` op is tested below.
    commit_ends_composition(
        patch_a(PropsPatch {
            focusable: Patch::Set(false.into()),
            ..PropsPatch::default()
        }),
        true,
    )
}

/// A `focus` op that takes focus from the composing input, secure or not, ends the
/// composition as Tab does: the mark becomes plain text there, after the blur, and no
/// late callback reaches another input.
#[test]
fn a_focus_request_commits_the_composition_and_ends_the_session() -> TestResult {
    for secure in [false, true] {
        for (op, focused) in [(focus(B, true), Some(id(B))), (focus(A, false), None)] {
            let mut app = TestAppContext::single();
            let mut pair = pair_with(&mut app, |props| props.secure = secure, |_| {})?;
            pair.mark(COMPOSED);
            pair.take_events();
            // A request that changes nothing ends nothing.
            pair.commit(vec![focus(A, true), focus(B, false)])?;
            assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), Some((0, 7)))));
            assert!(!pair.resetting());

            pair.commit(vec![op])?;
            assert_eq!(pair.focused(), focused);
            assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
            let events = pair.take_events();
            let expected: &[&str] = if focused.is_some() {
                &["blur", "focus", "text"]
            } else {
                &["blur", "text"]
            };
            assert_eq!(kinds(&events), expected, "secure {secure}");
            assert!(pair.resetting());
            pair.late_callbacks();
            assert_eq!(pair.state(B), Some((String::new(), (0, 0), None)));
            assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
            pair.cx.run_until_parked();
            assert_eq!((pair.prepared.get(), pair.discarded.get()), (1, 1));
        }
    }
    Ok(())
}

#[test]
fn detaching_the_composing_input_commits_and_ends_the_session() -> TestResult {
    commit_ends_composition(
        vec![Op::Remove {
            parent: id(0),
            child: id(A),
        }],
        true,
    )
}

/// Toggling `secure` ends the composition whichever way it goes: the mark becomes plain
/// text in the input, which keeps focus, and the platform session is discarded.
#[test]
fn toggling_secure_commits_and_ends_the_session() -> TestResult {
    for secure in [true, false] {
        let mut app = TestAppContext::single();
        let mut pair = pair_with(&mut app, |props| props.secure = !secure, |_| {})?;
        let toggle = |secure| {
            patch_a(PropsPatch {
                input: Some(Box::new(dekto_core::TextInputPatch {
                    secure: Patch::Set(secure),
                    ..dekto_core::TextInputPatch::default()
                })),
                ..PropsPatch::default()
            })
        };
        pair.mark(COMPOSED);
        pair.take_events();
        // Declaring what already holds ends nothing.
        pair.commit(toggle(!secure))?;
        assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), Some((0, 7)))));
        assert!(!pair.resetting());
        pair.commit(toggle(secure))?;
        assert_eq!(pair.focused(), Some(id(A)));
        assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
        assert_eq!(pair.take_marks(), [(A, false)]);
        assert!(pair.resetting());
        pair.late_callbacks();
        assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
        pair.cx.run_until_parked();
        assert_eq!((pair.prepared.get(), pair.discarded.get()), (1, 1));
        // The input composes again under its new flag.
        pair.mark("g");
        assert_eq!(pair.state(A), Some(("にほng".into(), (8, 8), Some((7, 8)))));
        assert!(!pair.resetting());
    }
    Ok(())
}

#[test]
fn no_reset_is_requested_without_a_mark() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.cx.simulate_keystrokes("a tab");
    assert_eq!(pair.focused(), Some(id(B)));
    // A composition the input method itself committed has ended already.
    pair.mark("g");
    pair.insert("ご");
    pair.cx.simulate_keystrokes("shift-tab");
    pair.draw();
    let point = pair.inside(A, 1.0)?;
    pair.cx.simulate_click(point, Modifiers::default());
    pair.commit(patch_a(PropsPatch {
        hidden: Patch::Set(true),
        ..PropsPatch::default()
    }))?;
    assert_eq!(pair.state(B), Some(("ご".into(), (3, 3), None)));
    assert_eq!(pair.prepared.get(), 0);
    assert!(!pair.resetting());
    Ok(())
}

#[test]
fn a_click_in_the_composing_input_commits_then_places_the_caret() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.mark(COMPOSED);
    pair.draw();
    pair.take_events();
    let start = pair.inside(A, 0.5)?;
    pair.press_unparked(start);
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (0, 0), None)));
    // The commit snapshot precedes the caret move.
    let events = pair.take_events();
    let EventKind::ChangeText(first) = &events.first().ok_or("no event")?.kind else {
        return Err("the first event is not a snapshot".into());
    };
    assert_eq!(first.composing(), None);
    assert_eq!(first.selection().head.0, 3);
    assert!(pair.resetting());
    pair.late_callbacks();
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (0, 0), None)));
    pair.release(start);
    assert!(!pair.resetting());
    assert_eq!(pair.prepared.get(), 1);
    Ok(())
}

#[test]
fn an_input_method_commit_before_the_click_needs_no_reset() -> TestResult {
    // AppKit offers mouseDown to the input context before GPUI; an input method that
    // commits there leaves no mark for the press to end.
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.mark(COMPOSED);
    pair.insert(COMPOSED);
    pair.draw();
    let start = pair.inside(A, 0.5)?;
    pair.cx.simulate_click(start, Modifiers::default());
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (0, 0), None)));
    assert_eq!(pair.prepared.get(), 0);
    Ok(())
}

#[test]
fn a_click_in_another_input_commits_then_focuses_and_places_its_caret() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.mark(COMPOSED);
    pair.draw();
    let in_b = pair.inside(B, 0.5)?;
    pair.press_unparked(in_b);
    assert_eq!(pair.focused(), Some(id(B)));
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
    assert!(pair.resetting());
    pair.late_callbacks();
    assert_eq!(pair.state(B), Some((String::new(), (0, 0), None)));
    pair.release(in_b);
    pair.mark("g");
    assert_eq!(pair.state(B), Some(("g".into(), (1, 1), Some((0, 1)))));
    assert_eq!(pair.prepared.get(), 1);
    Ok(())
}

fn kinds(events: &[Event]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match &event.kind {
            EventKind::Disclosure(_) => "disclosure",
            EventKind::ListRange(_) => "list_range",
            EventKind::KeyDown { .. } => "down",
            EventKind::KeyUp { .. } => "up",
            EventKind::ChangeText(_) => "text",
            EventKind::ValueChange(_) => "value",
            EventKind::SlideStart => "slide_start",
            EventKind::SlideEnd => "slide_end",
            EventKind::Submit => "submit",
            EventKind::RequestClose => "request_close",
            EventKind::WindowKey => "window_key",
            EventKind::Show => "show",
            EventKind::MenuSelect { .. } => "menu_select",
            EventKind::Dismiss => "dismiss",
            EventKind::ContextMenu(_) => "context_menu",
            EventKind::DropFiles(_) => "drop_files",
            EventKind::ToolbarOverflow(_) => "toolbar_overflow",
            EventKind::SelectionChange(_) => "selection_change",
            EventKind::RowAction(_) => "row_action",
            EventKind::SplitChange(_) => "split_change",
            EventKind::LayoutChange(_) => "layout_change",
            EventKind::AtEndChange { .. } => "at_end_change",
            EventKind::Reorder(_) => "reorder",
            EventKind::Press => "press",
            EventKind::Focus => "focus",
            EventKind::Blur => "blur",
            EventKind::ImageLoadStart { .. }
            | EventKind::ImageLoad { .. }
            | EventKind::ImageError { .. } => "image",
        })
        .collect()
}

#[test]
fn enter_and_space_on_a_pressable_input_enter_text_and_never_press() -> TestResult {
    let mut app = TestAppContext::single();
    let pressed_style = Style {
        background: Some(
            Color {
                r: 200,
                g: 0,
                b: 0,
                a: 255,
            }
            .into(),
        ),
        ..Style::default()
    };
    let mut pair = pair_with(
        &mut app,
        |props| {
            props.props.press = true;
            props.props.pressed_style = Overlay::new(pressed_style);
        },
        |_| {},
    )?;
    pair.cx.simulate_keystrokes("enter");
    assert_eq!(kinds(&pair.take_events()), ["down", "submit"]);
    let entity = pair.entity.clone();
    let space = Keystroke::parse("space").map_err(|error| error.to_string())?;
    pair.cx.update(|window, cx| {
        window.dispatch_keystroke(space.clone(), cx);
    });
    let held = pair.cx.update(|_, cx| entity.read(cx).renderer.pressed());
    assert!(held.is_empty(), "Space shows no pressed style on an input");
    pair.cx
        .simulate_event(gpui::KeyUpEvent { keystroke: space });
    assert_eq!(kinds(&pair.take_events()), ["down", "text", "up"]);
    assert_eq!(pair.state(A), Some((" ".into(), (1, 1), None)));
    // A pointer press on the same input is delivered.
    pair.draw();
    let point = pair.inside(A, 1.0)?;
    pair.cx.simulate_click(point, Modifiers::default());
    let events = pair.take_events();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == EventKind::Press)
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        [id(A)]
    );
    Ok(())
}

/// `AppKit` gives the input method each key first while there is marked text, and GPUI sends
/// on only what it passes back. So a submitting key that arrives here ends the composition:
/// `submit` never comes while an app's last snapshot says that text is composed.
#[test]
fn a_submitting_key_the_input_method_passes_on_ends_the_composition_first() -> TestResult {
    let multiline = |enter| Multiline::new(enter, 1, None).map(Some);
    for (key, multiline) in [
        ("enter", None),
        ("enter", multiline(InputEnter::Submit)?),
        ("cmd-enter", multiline(InputEnter::Submit)?),
        ("cmd-enter", multiline(InputEnter::Newline)?),
    ] {
        let mut app = TestAppContext::single();
        let mut pair = pair_with(&mut app, |props| props.multiline = multiline, |_| {})?;
        pair.mark(COMPOSED);
        pair.take_events();
        pair.key_unparked(key)?;
        let events = pair.take_events();
        assert_eq!(kinds(&events), ["down", "text", "submit", "up"], "{key}");
        let EventKind::ChangeText(change) = &events[1].kind else {
            return Err("expected the settled text".into());
        };
        assert_eq!((change.text(), change.composing()), (COMPOSED, None));
        assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
        // What the input method still sends of that composition reaches no input.
        assert!(pair.resetting());
        pair.late_callbacks();
        assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), None)));
        pair.cx.run_until_parked();
        assert_eq!((pair.prepared.get(), pair.discarded.get()), (1, 1));
        // Without a composition the key submits and asks for no reset.
        pair.key_unparked(key)?;
        assert_eq!(
            kinds(&pair.take_events()),
            ["down", "submit", "up"],
            "{key}"
        );
        assert!(!pair.resetting());
    }
    Ok(())
}

#[test]
fn marked_text_is_underlined_exactly_under_the_marked_range() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.insert("ab");
    pair.mark("cd");
    assert_eq!(pair.state(A), Some(("abcd".into(), (4, 4), Some((2, 4)))));
    pair.draw();
    let (underline, clip) = pair.painted_mark(A).ok_or("input not painted")?;
    let underline = underline.ok_or("no underline under the mark")?;
    let entity = pair.entity.clone();
    let (left, right) = pair.cx.update(|_, cx| {
        let surface = entity.read(cx);
        let caret = |offset: usize| {
            surface.renderer.input_range_bounds(
                surface.tree(cx),
                id(A),
                utf16(offset)..utf16(offset),
            )
        };
        (caret(2), caret(4))
    });
    let (left, right) = (left.ok_or("no geometry")?, right.ok_or("no geometry")?);
    assert_eq!(underline.origin.x, left.origin.x);
    assert_eq!(underline.origin.x + underline.size.width, right.origin.x);
    assert_eq!(underline.size.height, px(1.0));
    assert_eq!(
        underline.origin.y + underline.size.height,
        left.origin.y + left.size.height,
        "the underline sits on the bottom of the line box"
    );
    assert!(clip.contains(&underline.origin));
    pair.handler(Surface::unmark_text);
    pair.draw();
    let (underline, _) = pair.painted_mark(A).ok_or("input not painted")?;
    assert_eq!(underline, None, "a committed mark is not underlined");
    Ok(())
}

fn utf16(offset: usize) -> dekto_core::editing::Utf16Offset {
    dekto_core::editing::Utf16Offset(offset)
}

#[test]
fn inputs_show_the_i_beam_unless_their_style_sets_a_cursor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pair = pair_with(
        &mut app,
        |_| {},
        |props| props.props.style.cursor = Some(Cursor::Pointer),
    )?;
    let entity = pair.entity.clone();
    let cursor_at = |pair: &mut Pair, node: u64| -> Result<Cursor, Box<dyn Error>> {
        let position = pair.inside(node, 5.0)?;
        pair.cx
            .simulate_mouse_move(position, None, Modifiers::default());
        Ok(pair.cx.update(|_, cx| entity.read(cx).renderer.cursor()))
    };
    assert_eq!(cursor_at(&mut pair, A)?, Cursor::Text);
    assert_eq!(cursor_at(&mut pair, B)?, Cursor::Pointer);
    assert_eq!(cursor_at(&mut pair, OTHER)?, Cursor::Default);
    assert_eq!(cursor_at(&mut pair, A)?, Cursor::Text);
    Ok(())
}

#[test]
fn hiding_an_ancestor_delivers_the_final_snapshot_after_blur() -> TestResult {
    const PARENT: u64 = 65_539;
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.commit(vec![
        view(PARENT, Props::default()),
        append(0, PARENT),
        Op::Remove {
            parent: id(0),
            child: id(A),
        },
        append(PARENT, A),
    ])?;
    // Reparenting loses focus; B, OTHER, then A are the traversal order.
    pair.cx.simulate_keystrokes("tab tab tab");
    assert_eq!(pair.focused(), Some(id(A)));
    pair.mark(COMPOSED);
    pair.take_events();
    pair.commit(vec![Op::Patch {
        id: id(PARENT),
        props: PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    }])?;
    let events = pair.take_events();
    assert_eq!(kinds(&events), ["blur", "text"]);
    assert!(events.iter().all(|event| event.node == id(A)));
    let EventKind::ChangeText(change) = &events.get(1).ok_or("missing final snapshot")?.kind else {
        return Err("expected final snapshot".into());
    };
    assert_eq!(change.text(), COMPOSED);
    assert_eq!(change.composing(), None);
    Ok(())
}

#[test]
fn a_text_set_value_mid_composition_replaces_the_marked_text_and_ends_the_session() -> TestResult {
    use gpui::accesskit::{Action, ActionData};
    let mut app = TestAppContext::single();
    let mut pair = pair(&mut app)?;
    pair.mark(COMPOSED);
    pair.take_events();
    // A set on another input leaves A's composition alone.
    pair.request(B, Action::SetValue, Some(&ActionData::Value("b".into())));
    assert_eq!(pair.state(B), Some(("b".into(), (1, 1), None)));
    assert_eq!(pair.state(A), Some((COMPOSED.into(), (7, 7), Some((0, 7)))));
    assert_eq!(pair.take_marks(), [(B, false)]);
    assert!(!pair.resetting());
    // On A, one edit replaces the marked text with the rest, one snapshot reports no
    // composition, and the platform session is discarded.
    pair.request(A, Action::SetValue, Some(&ActionData::Value("abc".into())));
    assert_eq!(pair.state(A), Some(("abc".into(), (3, 3), None)));
    assert_eq!(pair.take_marks(), [(A, false)]);
    assert!(pair.resetting());
    pair.cx.run_until_parked();
    assert_eq!((pair.prepared.get(), pair.discarded.get()), (1, 1));
    assert!(!pair.resetting());
    // Undo takes back the set and the composition it ended in one step.
    pair.key_with(
        "z",
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(pair.state(A), Some((String::new(), (0, 0), None)));
    Ok(())
}
