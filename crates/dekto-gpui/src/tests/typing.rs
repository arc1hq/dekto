//! Typing into a `TextInput` through the production surface: keys through GPUI key
//! dispatch, text through the input handler the element registers, and the platform
//! text callbacks called directly where the test platform has no route to them (IME).
use super::{fixtures::*, *};
use dekto_core::editing::{ByteOffset, grapheme_range};
use dekto_core::{Patch, PropsPatch, TextInputPatch, TextInputProps, TextRange, TextSelection};
use gpui::{EntityInputHandler, VisualTestContext};

pub(super) const INPUT: u64 = 65_536;
const OTHER: u64 = 65_537;

pub(super) type Events = Rc<RefCell<Vec<Event>>>;

/// Text, byte selection (anchor, head), byte mark (start, end) and edit revision.
pub(super) type State = (String, (usize, usize), Option<(usize, usize)>, u64);

/// A range with `start > end`: no platform sends one, but the handler must survive it.
fn reversed(start: usize, end: usize) -> std::ops::Range<usize> {
    std::ops::Range { start, end }
}

pub(super) struct Field {
    pub(super) entity: gpui::Entity<Surface>,
    pub(super) cx: VisualTestContext,
    pub(super) events: Events,
}

/// A focused 200×30 input holding `text`, followed by a focusable view; `configure`
/// adjusts the input's props. Focus comes from Tab, and the events so far are cleared.
pub(super) fn field(
    app: &mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut TextInputProps),
) -> Result<Field, Box<dyn Error>> {
    let events: Events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut props = TextInputProps::default();
    *props.props.style = sized(200.0, 30.0);
    props.default_value = text.into();
    props.change_text = true;
    props.submit = true;
    configure(&mut props);
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut cx = cx.clone();
    commit(
        &mut cx,
        &entity,
        vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(props)),
            },
            append(0, INPUT),
            view(
                OTHER,
                Props {
                    focusable: true.into(),
                    style: (sized(100.0, 40.0)).into(),
                    ..Props::default()
                },
            ),
            append(0, OTHER),
        ],
    )?;
    let mut field = Field { entity, cx, events };
    field.keys("tab");
    assert_eq!(field.focused(), Some(id(INPUT)));
    field.redraw();
    field.events.borrow_mut().clear();
    Ok(field)
}

impl Field {
    pub(super) fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
    }

    /// Types through GPUI's keystroke path: key dispatch first, then the registered
    /// platform input handler, as the platform does for unconsumed printable keys.
    pub(super) fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
    }

    pub(super) fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// The focused input, if the focus target is one.
    pub(super) fn focused(&mut self) -> Option<NodeId> {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            let surface = entity.read(cx);
            surface.renderer.focused_input(surface.tree(cx))
        })
    }

    /// Calls the surface's platform text handler as the platform would.
    pub(super) fn handler<R>(
        &mut self,
        call: impl FnOnce(&mut Surface, &mut gpui::Window, &mut gpui::Context<Surface>) -> R,
    ) -> R {
        super::support::platform_call(&mut self.cx, &self.entity, call)
    }

    pub(super) fn state(&mut self) -> State {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            let edit = entity
                .read(cx)
                .tree(cx)
                .edit_state(id(INPUT))
                .expect("the test input is live");
            let selection = edit.selection();
            (
                edit.text().to_owned(),
                (selection.anchor.0, selection.head.0),
                edit.marked_range()
                    .map(|range| (range.start.0, range.end.0)),
                edit.revision(),
            )
        })
    }

    /// The platform's selection query, as (range, reversed).
    fn selected(&mut self, ignore_disabled_input: bool) -> Option<(std::ops::Range<usize>, bool)> {
        self.handler(|surface, window, cx| {
            surface
                .selected_text_range(ignore_disabled_input, window, cx)
                .map(plain)
        })
    }

    pub(super) fn text(&mut self) -> String {
        self.state().0
    }

    pub(super) fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    /// The `change_text` snapshots among the events so far, consuming all events.
    fn take_snapshots(&mut self) -> Vec<Snapshot> {
        self.take_events()
            .into_iter()
            .filter_map(|event| snapshot(&event))
            .collect()
    }
}

fn plain(selection: gpui::UTF16Selection) -> (std::ops::Range<usize>, bool) {
    (selection.range, selection.reversed)
}

/// A decoded `change_text` payload: text, revision, UTF-16 selection and mark.
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    text: String,
    revision: u64,
    selection: (usize, usize),
    composing: Option<(usize, usize)>,
}

fn snapshot(event: &Event) -> Option<Snapshot> {
    let EventKind::ChangeText(change) = &event.kind else {
        return None;
    };
    assert_eq!(event.node, id(INPUT));
    let TextSelection { anchor, head } = change.selection();
    Some(Snapshot {
        text: change.text().to_owned(),
        revision: change.revision(),
        selection: (anchor.0, head.0),
        composing: change
            .composing()
            .map(|TextRange { start, end }| (start.0, end.0)),
    })
}

fn snap(text: &str, revision: u64, selection: (usize, usize)) -> Snapshot {
    Snapshot {
        text: text.into(),
        revision,
        selection,
        composing: None,
    }
}

/// Short labels in event order, for asserting how kinds interleave.
pub(super) fn labels(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|event| match &event.kind {
            EventKind::Disclosure(_) => "disclosure".into(),
            EventKind::ListRange(_) => "list_range".into(),
            EventKind::KeyDown { key, .. } => format!("down:{}", key.as_str()),
            EventKind::KeyUp { key, .. } => format!("up:{}", key.as_str()),
            EventKind::ChangeText(change) => format!("text:{}", change.revision()),
            EventKind::ValueChange(_) => "value".into(),
            EventKind::SlideStart => "slide_start".into(),
            EventKind::SlideEnd => "slide_end".into(),
            EventKind::Submit => "submit".into(),
            EventKind::RequestClose => "request_close".into(),
            EventKind::WindowKey => "window_key".into(),
            EventKind::Show => "show".into(),
            EventKind::MenuSelect { .. } => "menu_select".into(),
            EventKind::Dismiss => "dismiss".into(),
            EventKind::ContextMenu(_) => "context_menu".into(),
            EventKind::DropFiles(_) => "drop_files".into(),
            EventKind::ToolbarOverflow(_) => "toolbar_overflow".into(),
            EventKind::SelectionChange(_) => "selection_change".into(),
            EventKind::RowAction(_) => "row_action".into(),
            EventKind::SplitChange(_) => "split_change".into(),
            EventKind::LayoutChange(_) => "layout_change".into(),
            EventKind::AtEndChange { .. } => "at_end_change".into(),
            EventKind::Reorder(_) => "reorder".into(),
            EventKind::Press => "press".into(),
            EventKind::Focus => format!("focus:{}", event.node.get()),
            EventKind::Blur => format!("blur:{}", event.node.get()),
            EventKind::ImageLoadStart { .. }
            | EventKind::ImageLoad { .. }
            | EventKind::ImageError { .. } => "image".into(),
        })
        .collect()
}

#[test]
fn typed_text_reaches_the_focused_input_and_is_painted() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "", |_| {})?;
    field.type_text("ab😀");
    assert_eq!(field.state(), ("ab😀".into(), (6, 6), None, 3));
    let events = field.take_events();
    // Every key reaches JS as a key event before the text it produced.
    assert_eq!(
        labels(&events),
        ["down:a", "text:1", "down:b", "text:2", "down:😀", "text:3"]
    );
    assert_eq!(
        events.iter().filter_map(snapshot).collect::<Vec<_>>(),
        [
            snap("a", 1, (1, 1)),
            snap("ab", 2, (2, 2)),
            snap("ab😀", 3, (4, 4)),
        ]
    );
    field.redraw();
    let entity = field.entity.clone();
    let painted = field
        .cx
        .update(|_, cx| entity.read(cx).renderer.painted_input(id(INPUT)))
        .ok_or("input was not painted")?;
    assert_eq!(painted.text.as_ref(), "ab😀");
    let caret = painted.caret.ok_or("focused input draws a caret")?;
    // The platform's caret query answers with exactly the painted caret.
    let queried = field.handler(|surface, window, cx| {
        surface.bounds_for_range(4..4, Bounds::default(), window, cx)
    });
    assert_eq!(queried, Some(caret));
    Ok(())
}

#[test]
fn backspace_and_delete_remove_whole_grapheme_clusters() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let family = "👨\u{200d}👩\u{200d}👧";
    let mut field = field(app, &format!("a{family}e\u{301}b"), |_| {})?;
    field.keys("left backspace");
    assert_eq!(field.text(), format!("a{family}b"));
    field.keys("backspace");
    assert_eq!(field.text(), "ab");
    assert_eq!(field.state().1, (1, 1));
    field.keys("left delete");
    assert_eq!(field.text(), "b");
    // A caret placed by the platform inside the family (between scalars) still
    // deletes the whole cluster in either direction.
    let mut field = field_with(app, &format!("{family}x"))?;
    field.handler(|surface, window, cx| {
        surface.set_selected_text_range(3..3, window, cx);
    });
    let head = field.state().1.1;
    assert!(grapheme_range(&field.text(), ByteOffset(head)).start.0 < head);
    field.keys("delete");
    assert_eq!(field.text(), "x");
    let mut field = field_with(app, &format!("{family}x"))?;
    field.handler(|surface, window, cx| {
        surface.set_selected_text_range(3..3, window, cx);
    });
    field.keys("backspace");
    assert_eq!(field.text(), "x");
    Ok(())
}

fn field_with(app: &mut TestAppContext, text: &str) -> Result<Field, Box<dyn Error>> {
    field(app, text, |_| {})
}

#[test]
fn shift_selection_crosses_the_anchor_and_typing_replaces_it() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "abcd", |_| {})?;
    field.keys("left shift-left shift-left");
    assert_eq!(field.state().1, (3, 1));
    field.keys("shift-right shift-right shift-right");
    assert_eq!(field.state().1, (3, 4));
    // The platform reads a forward selection as unreversed, a backward one as reversed.
    let selected = field.selected(false);
    assert_eq!(selected, Some((3..4, false)));
    field.keys("shift-home");
    assert_eq!(field.state().1, (3, 0));
    let selected = field.selected(false);
    assert_eq!(selected, Some((0..3, true)));
    field.keys("cmd-right");
    assert_eq!(field.state().1, (4, 4));
    field.keys("cmd-shift-left");
    assert_eq!(field.state().1, (4, 0));
    field.keys("end home");
    assert_eq!(field.state().1, (0, 0));
    field.keys("cmd-a");
    assert_eq!(field.state().1, (0, 4));
    field.take_events();
    field.type_text("x");
    assert_eq!(field.state().0, "x");
    assert_eq!(field.state().1, (1, 1));
    assert_eq!(field.take_snapshots().len(), 1);
    Ok(())
}

#[test]
fn composition_marks_then_commits_with_an_insertion_relative_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "ab", |_| {})?;
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "か", Some(0..1), window, cx);
    });
    // "か" is three UTF-8 bytes and one UTF-16 unit; the relative range selects it.
    assert_eq!(field.state(), ("abか".into(), (2, 5), Some((2, 5)), 1));
    let marked = field.handler(|surface, window, cx| surface.marked_text_range(window, cx));
    assert_eq!(marked, Some(2..3));
    // The next composition step replaces the mark, not the selection.
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "かな", Some(2..2), window, cx);
    });
    assert_eq!(field.state(), ("abかな".into(), (8, 8), Some((2, 8)), 2));
    field.handler(|surface, window, cx| {
        surface.replace_text_in_range(None, "仮名", window, cx);
    });
    assert_eq!(field.state(), ("ab仮名".into(), (8, 8), None, 3));
    // Unmarking keeps the composed text and only ends the composition.
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "x", None, window, cx);
        surface.unmark_text(window, cx);
    });
    assert_eq!(field.state(), ("ab仮名x".into(), (9, 9), None, 5));
    assert_eq!(
        field.take_snapshots(),
        [
            Snapshot {
                text: "abか".into(),
                revision: 1,
                selection: (2, 3),
                composing: Some((2, 3)),
            },
            Snapshot {
                text: "abかな".into(),
                revision: 2,
                selection: (4, 4),
                composing: Some((2, 4)),
            },
            snap("ab仮名", 3, (4, 4)),
            Snapshot {
                text: "ab仮名x".into(),
                revision: 4,
                selection: (5, 5),
                composing: Some((4, 5)),
            },
            snap("ab仮名x", 5, (5, 5)),
        ]
    );
    Ok(())
}

#[test]
fn platform_ranges_inside_a_surrogate_pair_are_adjusted_never_split() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "a😀b", |_| {})?;
    let mut read = |range: std::ops::Range<usize>| {
        field.handler(|surface, window, cx| {
            let mut adjusted = None;
            let text = surface.text_for_range(range, &mut adjusted, window, cx);
            (text, adjusted)
        })
    };
    assert_eq!(read(2..4), (Some("b".into()), Some(3..4)));
    assert_eq!(read(0..2), (Some("a😀".into()), Some(0..3)));
    assert_eq!(read(reversed(3, 1)), (Some("😀".into()), Some(1..3)));
    assert_eq!(read(9..usize::MAX), (Some(String::new()), Some(4..4)));
    // An insertion point inside the pair lands after it.
    field.handler(|surface, window, cx| {
        surface.replace_text_in_range(Some(2..2), "x", window, cx);
    });
    assert_eq!(field.text(), "a😀xb");
    // A reversed platform selection with an interior endpoint keeps its direction.
    field.handler(|surface, window, cx| {
        surface.set_selected_text_range(reversed(2, 1), window, cx);
    });
    let selected = field.selected(false);
    assert_eq!(selected, Some((1..3, true)));
    // Replacing an out-of-range span clamps to the end instead of panicking.
    field.handler(|surface, window, cx| {
        surface.replace_text_in_range(Some(usize::MAX - 1..usize::MAX), "!", window, cx);
        surface.replace_and_mark_text_in_range(
            Some(2..usize::MAX),
            "",
            Some(reversed(7, 2)),
            window,
            cx,
        );
    });
    assert_eq!(field.text(), "a😀");
    // Geometry remains available between an edit and the frame that paints it.
    let stale = field.handler(|surface, window, cx| {
        surface.replace_text_in_range(None, "c", window, cx);
        let stale = surface.bounds_for_range(0..1, Bounds::default(), window, cx);
        surface.replace_text_in_range(Some(3..4), "", window, cx);
        stale
    });
    assert!(stale.is_some());
    assert_eq!(field.text(), "a😀");
    field.redraw();
    let length = field.handler(Surface::text_length_utf16);
    assert_eq!(length, Some(3));
    let entity = field.entity.clone();
    let painted = field
        .cx
        .update(|_, cx| entity.read(cx).renderer.painted_input(id(INPUT)))
        .ok_or("input was not painted")?;
    let line = |offset: usize| painted.origin.x + painted.line.x_for_index(offset);
    let interior = field.handler(|surface, window, cx| {
        surface.bounds_for_range(2..2, Bounds::default(), window, cx)
    });
    let after_pair = field.handler(|surface, window, cx| {
        surface.bounds_for_range(3..3, Bounds::default(), window, cx)
    });
    assert_eq!(interior, after_pair);
    let span = field
        .handler(|surface, window, cx| {
            surface.bounds_for_range(0..3, Bounds::default(), window, cx)
        })
        .ok_or("painted text has geometry")?;
    assert_eq!(span.origin.x, line(0));
    assert_eq!(span.size.width, line(5) - line(0));
    let fragments = field.handler(|surface, window, cx| {
        surface.selection_bounds_for_range(0..3, Bounds::default(), window, cx)
    });
    assert_eq!(fragments, [span]);
    // Every point along the line maps to 0, 1 or 3, never into the pair.
    let mut x = painted.clip.origin.x;
    while x < painted.clip.origin.x + painted.clip.size.width {
        let point = gpui::point(x, painted.clip.origin.y + px(1.0));
        let index = field
            .handler(|surface, window, cx| surface.character_index_for_point(point, window, cx));
        assert!(matches!(index, Some(0 | 1 | 3)), "{x:?} → {index:?}");
        x += px(1.5);
    }
    let outside = field.handler(|surface, window, cx| {
        surface.character_index_for_point(gpui::point(px(1.0), px(500.0)), window, cx)
    });
    assert_eq!(outside, None);
    Ok(())
}

#[test]
fn read_only_inputs_reject_text_but_keep_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "ab", |props| props.editable = false)?;
    field.type_text("x");
    field.keys("backspace delete");
    field.handler(|surface, window, cx| {
        surface.replace_text_in_range(Some(0..2), "", window, cx);
        surface.replace_and_mark_text_in_range(None, "か", None, window, cx);
    });
    assert_eq!(field.state(), ("ab".into(), (2, 2), None, 0));
    assert!(field.take_snapshots().is_empty());
    field.keys("left cmd-a");
    assert_eq!(field.state(), ("ab".into(), (0, 2), None, 2));
    assert_eq!(
        field.take_snapshots(),
        [snap("ab", 1, (1, 1)), snap("ab", 2, (0, 2))]
    );
    let (accepts, disabled, ignored) = field.handler(|surface, window, cx| {
        (
            surface.accepts_text_input(window, cx),
            surface.selected_text_range(false, window, cx).map(plain),
            surface.selected_text_range(true, window, cx).map(plain),
        )
    });
    assert!(!accepts);
    assert_eq!(disabled, None);
    assert_eq!(ignored, Some((0..2, false)));
    Ok(())
}

#[test]
fn max_length_rejects_an_over_limit_insert_atomically() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "ab", |props| props.max_length_utf16 = Some(3))?;
    // The pair would make four units; neither half is inserted.
    field.type_text("😀");
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "かな", None, window, cx);
    });
    assert_eq!(field.state(), ("ab".into(), (2, 2), None, 0));
    assert!(field.take_snapshots().is_empty());
    field.type_text("c");
    assert_eq!(field.text(), "abc");
    field.type_text("d");
    assert_eq!(field.text(), "abc");
    // Replacing a selection only counts the result: three units become two.
    field.keys("cmd-a");
    field.type_text("😀");
    assert_eq!(field.state(), ("😀".into(), (4, 4), None, 3));
    Ok(())
}

#[test]
fn platform_callbacks_after_focus_moved_or_destruction_are_no_ops() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "ab", |_| {})?;
    field.keys("tab");
    assert_eq!(field.focused(), None);
    let before = field.state();
    let probe = |field: &mut Field| {
        field.handler(|surface, window, cx| {
            surface.replace_text_in_range(None, "x", window, cx);
            surface.replace_and_mark_text_in_range(None, "y", None, window, cx);
            surface.unmark_text(window, cx);
            surface.set_selected_text_range(0..1, window, cx);
            let mut adjusted = None;
            (
                surface.text_for_range(0..1, &mut adjusted, window, cx),
                adjusted,
                surface.selected_text_range(true, window, cx).map(plain),
                surface.marked_text_range(window, cx),
                surface.bounds_for_range(0..1, Bounds::default(), window, cx),
                surface.character_index_for_point(gpui::point(px(5.0), px(5.0)), window, cx),
                surface.text_length_utf16(window, cx),
                surface.accepts_text_input(window, cx),
            )
        })
    };
    assert_eq!(
        probe(&mut field),
        (None, None, None, None, None, None, None, false)
    );
    assert_eq!(field.state(), before);
    // With a view focused no handler is registered, so typed text goes nowhere.
    field.redraw();
    field.type_text("z");
    assert_eq!(field.state(), before);
    assert!(field.take_snapshots().is_empty());
    // Destroying the focused input clears focus; late callbacks still do nothing.
    field.keys("shift-tab");
    assert_eq!(field.focused(), Some(id(INPUT)));
    let entity = field.entity.clone();
    commit(
        &mut field.cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(INPUT),
            },
            Op::Destroy { id: id(INPUT) },
        ],
    )?;
    assert_eq!(field.focused(), None);
    assert_eq!(
        probe(&mut field),
        (None, None, None, None, None, None, None, false)
    );
    field.type_text("z");
    field.keys("backspace left");
    assert!(
        field
            .take_events()
            .iter()
            .all(|event| !matches!(event.kind, EventKind::ChangeText(_)))
    );
    Ok(())
}

#[test]
fn snapshots_are_posted_only_on_change_and_only_when_subscribed() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "", |props| props.change_text = false)?;
    field.type_text("ab");
    assert_eq!(field.text(), "ab");
    assert_eq!(
        labels(&field.take_events()),
        ["down:a", "down:b"],
        "an unsubscribed input posts key events only"
    );
    let entity = field.entity.clone();
    commit(
        &mut field.cx,
        &entity,
        vec![Op::Patch {
            id: id(INPUT),
            props: PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    change_text: Patch::Set(true),
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        }],
    )?;
    field.take_events();
    // Commands that change nothing post nothing.
    field.keys("end right cmd-right");
    field.handler(Surface::unmark_text);
    assert!(field.take_snapshots().is_empty());
    field.keys("home");
    assert_eq!(field.take_snapshots(), [snap("ab", 3, (0, 0))]);
    // A pointer press that moves the caret posts too; one that does not, does not.
    field.redraw();
    let painted = field
        .cx
        .update(|_, cx| entity.read(cx).renderer.painted_input(id(INPUT)))
        .ok_or("input was not painted")?;
    let y = painted.clip.origin.y + painted.clip.size.height / 2.0;
    let end = painted.origin.x + painted.line.x_for_index(2) + px(4.0);
    field
        .cx
        .simulate_click(gpui::point(end, y), gpui::Modifiers::default());
    assert_eq!(field.take_snapshots(), [snap("ab", 4, (2, 2))]);
    field
        .cx
        .simulate_click(gpui::point(end, y), gpui::Modifiers::default());
    assert!(field.take_snapshots().is_empty());
    Ok(())
}

#[test]
fn enter_submits_after_the_text_snapshot_and_never_inserts() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "", |_| {})?;
    field.type_text("a");
    field.keys("enter");
    assert_eq!(field.text(), "a");
    assert_eq!(
        labels(&field.take_events()),
        ["down:a", "text:1", "down:enter", "submit"]
    );
    // Tab leaves the input without inserting a tab.
    field.keys("tab");
    assert_eq!(field.text(), "a");
    assert_eq!(
        labels(&field.take_events()),
        ["down:tab", "blur:65536", "focus:65537"]
    );
    let mut field = field_with_submit_off(app)?;
    field.keys("enter");
    assert_eq!(field.text(), "");
    assert_eq!(labels(&field.take_events()), ["down:enter"]);
    Ok(())
}

fn field_with_submit_off(app: &mut TestAppContext) -> Result<Field, Box<dyn Error>> {
    field(app, "", |props| props.submit = false)
}

#[test]
fn typing_and_painting_continue_while_js_consumes_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "", |_| {})?;
    // A stalled JS thread: a bounded queue that nobody drains, posted to without
    // waiting, exactly as the runner forwards events.
    let (sender, receiver) = std::sync::mpsc::sync_channel::<Event>(4);
    let refused = Rc::new(std::cell::Cell::new(0_u32));
    let counted = refused.clone();
    let entity = field.entity.clone();
    field.cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                core.event = Rc::new(move |event| {
                    if sender.try_send(event).is_err() {
                        counted.set(counted.get() + 1);
                    }
                });
            });
        });
    });
    let typed = "abcdefghijklmnopqrstuvwxyz".repeat(4);
    for (index, character) in typed.chars().enumerate() {
        field.type_text(&character.to_string());
        if index % 13 == 0 {
            field.redraw();
        }
    }
    field.redraw();
    assert_eq!(field.text(), typed);
    let painted = field
        .cx
        .update(|_, cx| entity.read(cx).renderer.painted_input(id(INPUT)))
        .ok_or("input was not painted")?;
    assert_eq!(painted.text.as_ref(), typed);
    assert!(painted.caret.is_some());
    assert!(refused.get() > 0, "the queue filled and posts were refused");
    drop(receiver);
    Ok(())
}

/// Editing keys that change nothing (at an edge, in an empty input) still reach JS
/// as key events and still stay away from platform text input.
#[test]
fn key_events_still_reach_js_for_consumed_editing_keys() -> TestResult {
    let mut app = TestAppContext::single();
    let app = &mut app;
    let mut field = field(app, "", |_| {})?;
    field.keys("backspace left cmd-a");
    assert_eq!(field.state(), (String::new(), (0, 0), None, 0));
    assert_eq!(
        labels(&field.take_events()),
        ["down:backspace", "down:left", "down:a"]
    );
    Ok(())
}

#[test]
fn ime_geometry_survives_edits_and_refreshes_only_after_changed_focused_paints() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "old", |_| {})?;
    let invalidations = |field: &mut Field| {
        let entity = field.entity.clone();
        field.cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .input_coordinate_invalidations(id(INPUT))
        })
    };
    let before = invalidations(&mut field).ok_or("no input")?;
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(before));
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(
            Some(0..3),
            "かな".repeat(100).as_str(),
            Some(200..200),
            window,
            cx,
        );
        let content = surface
            .renderer
            .input_content_bounds(id(INPUT))
            .ok_or("no content")?;
        for range in [0..0, 0..200, 200..200, usize::MAX..usize::MAX] {
            let rect = surface
                .bounds_for_range(range, Bounds::default(), window, cx)
                .ok_or("missing fallback")?;
            assert!(rect.size.height > px(0.0));
            assert!(rect.origin.x >= content.origin.x && rect.right() <= content.right());
            assert!(rect.origin.y >= content.origin.y && rect.bottom() <= content.bottom());
        }
        let point = gpui::point(content.origin.x + px(1.0), content.origin.y + px(1.0));
        assert!(
            surface
                .character_index_for_point(point, window, cx)
                .is_some()
        );
        Ok::<_, Box<dyn Error>>(())
    })?;
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(before + 1));
    let caret = field.handler(|surface, window, cx| {
        surface.bounds_for_range(200..200, Bounds::default(), window, cx)
    });
    let entity = field.entity.clone();
    let painted = field
        .cx
        .update(|_, cx| entity.read(cx).renderer.painted_input(id(INPUT)))
        .ok_or("not painted")?;
    assert_eq!(caret, painted.caret);
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(before + 1));
    field.handler(|surface, window, cx| {
        surface.set_selected_text_range(0..0, window, cx);
        let rect = surface
            .bounds_for_range(0..0, Bounds::default(), window, cx)
            .ok_or("no fallback after selection")?;
        let content = surface
            .renderer
            .input_content_bounds(id(INPUT))
            .ok_or("no content")?;
        assert!(rect.origin.x >= content.origin.x && rect.right() <= content.right());
        Ok::<_, Box<dyn Error>>(())
    })?;
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(before + 2));
    // Restyling drops the old shaping's validity but must retain fallback coordinates.
    commit(
        &mut field.cx,
        &field.entity.clone(),
        vec![Op::Patch {
            id: id(INPUT),
            props: PropsPatch {
                style: Patch::Set((sized(80.0, 40.0)).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(before + 3));
    field.keys("tab");
    let unfocused = invalidations(&mut field);
    field.redraw();
    assert_eq!(invalidations(&mut field), unfocused);
    assert_eq!(
        field.handler(|surface, window, cx| surface.bounds_for_range(
            0..0,
            Bounds::default(),
            window,
            cx
        )),
        None
    );
    Ok(())
}

#[test]
fn a_never_recorded_input_without_a_known_content_box_returns_none() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", |_| {})?;
    field.handler(|surface, window, cx| {
        // Rebuild renderer storage without painting, then focus through the native key path.
        surface.renderer = crate::retained::Renderer::new(surface.tree(cx), id(0));
        surface.lease(cx, |renderer, core, _| {
            renderer.key(
                &mut core.tree,
                "tab",
                dekto_core::Modifiers::default(),
                true,
                false,
            )
        });
        assert_eq!(surface.renderer.input_content_bounds(id(INPUT)), None);
        assert_eq!(
            surface.renderer.input_range_bounds(
                surface.tree(cx),
                id(INPUT),
                dekto_core::editing::Utf16Offset(0)..dekto_core::editing::Utf16Offset(0)
            ),
            None
        );
        let content = Bounds {
            origin: gpui::point(px(20.0), px(30.0)),
            size: size(px(200.0), px(30.0)),
        };
        // Registration can use the surface box before the field has geometry;
        // that box does not establish the field's content box.
        assert_eq!(surface.bounds_for_range(0..0, content, window, cx), None);
    });
    Ok(())
}

impl Field {
    pub(super) fn clipboard(&mut self, text: &str) {
        self.cx.update(|_, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
        });
    }

    pub(super) fn copied(&mut self) -> Option<String> {
        self.cx
            .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
    }
}

#[test]
fn clipboard_round_trip_and_empty_copy_cut_are_native() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "hello 😀", |_| {})?;
    field.clipboard("sentinel");
    field.keys("cmd-c cmd-x");
    assert_eq!(field.copied().as_deref(), Some("sentinel"));
    assert_eq!(field.text(), "hello 😀");
    field.keys("cmd-a cmd-c");
    assert_eq!(field.copied().as_deref(), Some("hello 😀"));
    field.keys("cmd-x");
    assert_eq!(field.text(), "");
    field.keys("cmd-v");
    assert_eq!(field.text(), "hello 😀");
    // GPUI fallback must not insert the shortcut's printable key as well.
    assert_eq!(field.state().3, 3);
    assert_eq!(field.take_snapshots().len(), 3);
    Ok(())
}

#[test]
fn clipboard_paste_normalizes_lines_and_refuses_limits_atomically() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", |props| props.max_length_utf16 = Some(12))?;
    field.clipboard("a\r\nb\rc\nd\u{2028}e\u{2029}f");
    field.keys("cmd-v");
    assert_eq!(field.text(), "a b c d e f");
    let before = field.state();
    field.clipboard("😀");
    field.keys("cmd-v");
    assert_eq!(field.state(), before);
    field.clipboard(&"\r\n".repeat(dekto_core::MAX_TEXT_BYTES / 2 + 1));
    field.keys("cmd-v");
    assert_eq!(field.state(), before);
    field.keys("cmd-a");
    field.clipboard("😀");
    field.keys("cmd-v");
    assert_eq!(field.text(), "😀");
    Ok(())
}

#[test]
fn read_only_cut_copies_selection_and_refuses_deletion_and_paste() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "read only", |props| props.editable = false)?;
    field.keys("cmd-a");
    let before = field.state();
    field.keys("cmd-x cmd-v alt-backspace alt-delete cmd-backspace");
    assert_eq!(field.copied().as_deref(), Some("read only"));
    assert_eq!(field.state(), before);
    Ok(())
}

#[test]
fn word_and_line_commands_extend_cross_anchor_and_delete() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "one two three", |_| {})?;
    field.keys("alt-left");
    assert_eq!(field.state().1, (8, 8));
    field.keys("alt-shift-left");
    assert_eq!(field.state().1, (8, 4));
    field.keys("alt-shift-right alt-shift-right");
    assert_eq!(field.state().1, (8, 13));
    field.keys("cmd-left");
    assert_eq!(field.state().1, (0, 0));
    field.keys("alt-delete");
    assert_eq!(field.text(), " two three");
    field.keys("cmd-right alt-backspace");
    assert_eq!(field.text(), " two ");
    field.keys("cmd-backspace");
    assert_eq!(field.text(), "");
    Ok(())
}

#[test]
fn forwarded_composition_commands_keep_existing_mark_rules() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "a ", |_| {})?;
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "かな", None, window, cx);
    });
    field.keys("alt-shift-left cmd-c");
    assert_eq!(field.state().2, Some((2, 8)));
    assert_eq!(field.copied().as_deref(), Some("な"));
    field.clipboard("x");
    field.keys("cmd-v");
    assert_eq!(field.text(), "a x");
    assert_eq!(field.state().2, None);
    Ok(())
}

#[test]
fn option_printable_and_unknown_shortcuts_remain_unhandled() {
    let option = gpui::Modifiers {
        alt: true,
        ..gpui::Modifiers::default()
    };
    for key in ["e", "a", "space"] {
        assert_eq!(crate::retained::key_action(key, option), None);
    }
    let command = gpui::Modifiers {
        platform: true,
        ..gpui::Modifiers::default()
    };
    assert_eq!(crate::retained::key_action("q", command), None);
}

#[test]
fn clipboard_strings_are_concatenated_only_after_the_aggregate_size_check() {
    use gpui::{ClipboardEntry, ClipboardItem, ClipboardString};
    let mut item = ClipboardItem {
        entries: vec![
            ClipboardEntry::String(ClipboardString::new("a\r".into())),
            ClipboardEntry::String(ClipboardString::new("\nb".into())),
        ],
    };
    assert_eq!(
        crate::retained::KeyAction::clipboard_text(&item),
        Some("a\r\nb".into())
    );
    item.entries
        .push(ClipboardEntry::String(ClipboardString::new(
            "x".repeat(dekto_core::MAX_TEXT_BYTES),
        )));
    assert_eq!(crate::retained::KeyAction::clipboard_text(&item), None);
    assert_eq!(
        crate::retained::KeyAction::clipboard_text(&ClipboardItem::new_string(String::new())),
        None
    );
}

#[test]
fn backward_selection_cut_copies_document_order_and_deletes_only_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "a 😀", |_| {})?;
    field.keys("alt-shift-left cmd-x");
    assert_eq!(field.copied().as_deref(), Some("😀"));
    assert_eq!(field.text(), "a ");
    assert_eq!(field.state().1, (2, 2));
    Ok(())
}

#[test]
fn handled_clipboard_key_stops_even_a_platform_printable_fallback() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "a", |_| {})?;
    field.clipboard("b");
    field.cx.update(|window, cx| {
        window.dispatch_keystroke(
            gpui::Keystroke {
                modifiers: gpui::Modifiers {
                    platform: true,
                    ..gpui::Modifiers::default()
                },
                key: "v".into(),
                key_char: Some("v".into()),
            },
            cx,
        );
    });
    assert_eq!(field.text(), "ab");
    assert_eq!(labels(&field.take_events()), ["down:v", "text:1"]);
    Ok(())
}

#[test]
fn undo_redo_shortcuts_restore_selection_and_close_at_focus_changes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", |_| {})?;
    field.type_text("a");
    field.type_text("😀");
    field.keys("cmd-z");
    assert_eq!(field.text(), "");
    assert_eq!(field.state().1, (0, 0));
    field.keys("cmd-shift-z");
    assert_eq!(field.text(), "a😀");
    assert_eq!(field.state().1, (5, 5));
    field.keys("tab shift-tab");
    field.type_text("b");
    field.keys("cmd-z");
    assert_eq!(field.text(), "a😀");
    field.keys("cmd-a cmd-x cmd-z");
    assert_eq!(field.state().1, (0, 5));
    field.clipboard("paste");
    field.keys("cmd-v cmd-z");
    assert_eq!(field.text(), "a😀");
    Ok(())
}

#[test]
fn undo_without_history_consumes_printable_fallback_and_read_only_refuses_replay() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", |_| {})?;
    for shift in [false, true] {
        field.cx.update(|window, cx| {
            window.dispatch_keystroke(
                gpui::Keystroke {
                    modifiers: gpui::Modifiers {
                        platform: true,
                        shift,
                        ..gpui::Modifiers::default()
                    },
                    key: "z".into(),
                    key_char: Some("z".into()),
                },
                cx,
            );
        });
    }
    assert_eq!(field.text(), "");
    assert_eq!(field.state().3, 0);
    field.type_text("native");
    commit(
        &mut field.cx,
        &field.entity,
        vec![Op::Patch {
            id: id(INPUT),
            props: PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    editable: Patch::Set(false),
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        }],
    )?;
    let before = field.state();
    field.keys("cmd-z cmd-shift-z");
    assert_eq!(field.state(), before);
    commit(
        &mut field.cx,
        &field.entity,
        vec![Op::Patch {
            id: id(INPUT),
            props: PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    editable: Patch::Set(true),
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        }],
    )?;
    field.keys("cmd-z");
    assert_eq!(field.text(), "");
    Ok(())
}

#[test]
fn forwarded_undo_cancels_preedit_without_undoing_prior_typing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", |_| {})?;
    field.type_text("base");
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "かな", None, window, cx);
    });
    field.keys("cmd-z");
    assert_eq!(field.text(), "base");
    assert_eq!(field.state().2, None);
    field.keys("cmd-z");
    assert_eq!(field.text(), "");
    Ok(())
}

#[test]
fn multiline_ime_immediate_native_composition_matches_next_paint() -> Result<(), Box<dyn Error>> {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "old", |props| {
        props.multiline = Some(
            dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 2, Some(4))
                .expect("config"),
        );
    })?;
    let range = Bounds {
        origin: gpui::point(px(0.), px(0.)),
        size: gpui::size(px(800.), px(600.)),
    };
    let invalidations = |field: &mut Field| {
        field.handler(|surface, _, _| surface.renderer.input_coordinate_invalidations(id(INPUT)))
    };
    let initial = invalidations(&mut field).ok_or("input")?;
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(initial));
    let before = field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(
            Some(0..3),
            "marked first row with lots of wrapping content\n\n🙂last",
            None,
            window,
            cx,
        );
        let end = surface
            .tree(cx)
            .edit_state(id(INPUT))
            .map(|edit| edit.text().encode_utf16().count())
            .unwrap_or_default();
        surface.bounds_for_range(end..end, range, window, cx)
    });
    field.redraw();
    let after = field.handler(|surface, window, cx| {
        let end = surface
            .tree(cx)
            .edit_state(id(INPUT))
            .map(|edit| edit.text().encode_utf16().count())
            .unwrap_or_default();
        surface.bounds_for_range(end..end, range, window, cx)
    });
    assert_eq!(invalidations(&mut field), Some(initial + 1));
    field.redraw();
    assert_eq!(invalidations(&mut field), Some(initial + 1));
    assert!(before.is_some());
    assert_eq!(before, after);
    // The caret is on the fifth visual row (row 4), which the input scrolls up until
    // its bottom is flush with the 30-point field's bottom (MTI-5); the field sits at
    // the window's top-left.
    let before = before.ok_or("before")?;
    let offset = field
        .handler(|surface, _, _| surface.renderer.scroll_offset(id(INPUT)))
        .ok_or("input scroll")?
        .y;
    assert_eq!(before.bottom(), range.origin.y + px(30.));
    assert_eq!(
        before.origin.y + offset,
        range.origin.y + before.size.height * 4.
    );
    let committed = field.handler(|surface, window, cx| {
        surface.replace_text_in_range(Some(0..1), "new paragraph\n", window, cx);
        surface.bounds_for_range(14..14, range, window, cx)
    });
    field.redraw();
    assert_eq!(
        committed,
        field.handler(|surface, window, cx| surface.bounds_for_range(14..14, range, window, cx))
    );
    Ok(())
}

/// Moves the existing fixture under a popover without replacing its edit state.
fn wrap_in_popover(field: &mut Field, navigation: dekto_core::PopoverNavigation) -> TestResult {
    use dekto_core::{
        Finite, Layer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverSide,
    };
    const MENU: u64 = 65_538;
    commit(
        &mut field.cx,
        &field.entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(INPUT),
            },
            Op::Remove {
                parent: id(0),
                child: id(OTHER),
            },
            view(
                MENU,
                Props {
                    view: Layer::Popover(PopoverLayer {
                        anchor: PopoverAnchor::Point([Finite::new(0.0)?; 2]),
                        side: PopoverSide::Bottom,
                        align: PopoverAlign::Start,
                        offset: NonNegative::ZERO,
                        match_width: false,
                        navigation,
                        initial_focus: PopoverInitialFocus::First,
                    })
                    .into(),
                    style: sized(220.0, 100.0).into(),
                    ..Props::default()
                },
            ),
            Op::Patch {
                id: id(OTHER),
                props: PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(dekto_core::Accessibility {
                        label: dekto_core::AccessibilityText::new("abc".into())?,
                        ..dekto_core::Accessibility::default()
                    }))),
                    ..PropsPatch::default()
                },
            },
            append(MENU, INPUT),
            append(MENU, OTHER),
            append(0, MENU),
        ],
    )?;
    field.redraw();
    field.take_events();
    assert_eq!(field.focused(), Some(id(INPUT)));
    Ok(())
}

#[test]
fn menu_input_keeps_typing_space_and_editing_keys_but_down_only_navigates() -> TestResult {
    let mut app = TestAppContext::single();
    let multiline = dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None)?;
    let mut field = field(&mut app, "", |props| {
        props.multiline = Some(multiline);
    })?;
    wrap_in_popover(&mut field, dekto_core::PopoverNavigation::Menu)?;
    field.type_text("abc");
    field.keys("space");
    assert_eq!(field.text(), "abc ");
    assert_eq!(field.focused(), Some(id(INPUT)));
    field.keys("home");
    assert_eq!(field.state().1, (0, 0));
    assert_eq!(field.focused(), Some(id(INPUT)));
    field.keys("end");
    assert_eq!(field.state().1, (4, 4));
    assert_eq!(field.focused(), Some(id(INPUT)));
    field.keys("left backspace");
    assert_eq!(field.text(), "ab ");
    assert_eq!(field.state().1, (2, 2));
    let before = field.state();
    field.take_events();
    field.keys("down");
    assert_eq!(field.state(), before);
    assert_eq!(field.focused(), None);
    assert!(
        field
            .take_events()
            .iter()
            .any(|event| event.node == id(OTHER) && matches!(event.kind, EventKind::Focus))
    );
    field.keys("up");
    assert_eq!(field.focused(), Some(id(INPUT)));
    field.keys("up");
    assert_eq!(field.focused(), None);
    assert_eq!(field.state(), before);
    Ok(())
}

#[test]
fn input_keys_outside_menu_keep_existing_defaults() -> TestResult {
    for popover in [false, true] {
        let mut app = TestAppContext::single();
        let mut field = field(&mut app, "", |_| {})?;
        if popover {
            wrap_in_popover(&mut field, dekto_core::PopoverNavigation::Tab)?;
        }
        field.type_text("abc");
        field.keys("space home right delete end backspace");
        assert_eq!(field.text(), "ac");
        assert_eq!(field.state().1, (2, 2));
        assert_eq!(field.focused(), Some(id(INPUT)));
        field.keys("tab");
        assert_eq!(field.focused(), None);
    }
    Ok(())
}
