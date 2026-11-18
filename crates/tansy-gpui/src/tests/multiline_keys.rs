//! Multiline keys and pointer through the production surface: rows with a goal x,
//! visual line edges and wrap affinity, paragraph and page moves, visual-line
//! deletion, the Enter modes, and drags into rows scrolled out of view. The last test
//! drives `MultilineState` directly to count the work of one vertical move.
use super::*;
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc};
use tansy_core::{
    Batch, InputEnter, InputStateRequest, Kind, Length, Multiline, NonNegative, Op, TextInputProps,
    TextSelection,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const INPUT: u64 = 65_536;

/// Row height every test sets.
const LINE: f32 = 20.0;

/// The test text system advances every ASCII glyph by 0.6 em: 6 points at size 10.
const CHAR: f32 = 6.0;

fn id(node: u64) -> NodeId {
    NodeId::new(node).unwrap_or_else(|error| unreachable!("test id: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(NonNegative::new(value).unwrap_or_else(|error| unreachable!("{error}")))
}

/// `l0` to `l{count - 1}`, one short paragraph each.
fn lines(count: usize) -> String {
    (0..count)
        .map(|line| format!("l{line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A multiline input `width` points wide (the wrap width is one caret less) with
/// 20-point rows of 6-point glyphs, growing to `max` rows.
fn input(
    text: &str,
    width: f64,
    enter: InputEnter,
    max: Option<u64>,
) -> TestResult<TextInputProps> {
    let mut props = TextInputProps {
        multiline: Some(Multiline::new(enter, 1, max)?),
        default_value: text.into(),
        submit: true,
        change_text: true,
        ..TextInputProps::default()
    };
    props.props.style.width = Some(points(width));
    props.props.style.line_height = Some(NonNegative::new(f64::from(LINE))?);
    props.props.style.font_size = Some(NonNegative::new(10.0)?);
    props.props.style.shrink = Some(NonNegative::new(0.0)?);
    Ok(props)
}

struct Harness {
    entity: Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

/// `field` alone at the window's top-left, focused by Tab.
fn harness(app: &mut TestAppContext, field: TextInputProps) -> TestResult<Harness> {
    let root = NodeId::new(0)?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        let mut tree = Tree::new();
        tree.add_root(root)
            .unwrap_or_else(|error| unreachable!("test root: {error}"));
        Surface::new(
            tree,
            root,
            crate::Options::default().background,
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut harness = Harness {
        entity,
        cx: cx.clone(),
        events,
    };
    harness.commit(vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(field)),
        },
        Op::Append {
            parent: root,
            child: id(INPUT),
        },
    ])?;
    harness.cx.simulate_keystrokes("tab");
    harness.redraw();
    harness.events.borrow_mut().clear();
    Ok(harness)
}

impl Harness {
    fn commit(&mut self, ops: Vec<Op>) -> TestResult {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        self.redraw();
        Ok(())
    }

    fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// Each key, then a frame, as a user typing at human speed sees.
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.redraw();
        }
    }

    fn edit<R>(&mut self, read: impl FnOnce(&editing::EditState) -> R) -> TestResult<R> {
        let entity = self.entity.clone();
        self.cx
            .update(|_, cx| entity.read(cx).tree.edit_state(id(INPUT)).map(read))
            .ok_or_else(|| "edit state".into())
    }

    fn text(&mut self) -> TestResult<String> {
        self.edit(|edit| edit.text().to_owned())
    }

    fn head(&mut self) -> TestResult<usize> {
        self.edit(|edit| edit.selection().head.0)
    }

    fn selection(&mut self) -> TestResult<(usize, usize)> {
        self.edit(|edit| (edit.selection().anchor.0, edit.selection().head.0))
    }

    fn revision(&mut self) -> TestResult<u64> {
        self.edit(editing::EditState::revision)
    }

    fn read<R>(&mut self, read: impl FnOnce(&Renderer) -> R) -> R {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| read(&entity.read(cx).renderer))
    }

    /// The caret the last paint drew.
    fn caret(&mut self) -> TestResult<Bounds<Pixels>> {
        self.read(|renderer| {
            let slot = renderer.nodes.slot(id(INPUT))?;
            renderer
                .nodes
                .get(slot)
                .input_ref()?
                .multiline
                .as_ref()?
                .caret
        })
        .ok_or_else(|| "painted caret".into())
    }

    fn content(&mut self) -> TestResult<Bounds<Pixels>> {
        self.read(|renderer| renderer.input_content_bounds(id(INPUT)))
            .ok_or_else(|| "content box".into())
    }

    fn offset(&mut self) -> TestResult<Pixels> {
        self.read(|renderer| renderer.scroll_offset(id(INPUT)))
            .map(|offset| offset.y)
            .ok_or_else(|| "input scroll".into())
    }

    /// Submit events posted since the last call, and whether any snapshot was.
    fn take_events(&mut self) -> (usize, bool) {
        let events = std::mem::take(&mut *self.events.borrow_mut());
        let submits = events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::Submit))
            .count();
        let changed = events
            .iter()
            .any(|event| matches!(event.kind, EventKind::ChangeText(_)));
        (submits, changed)
    }

    /// A point `column` glyphs into visual row `row` (unscrolled) of the content box.
    fn at(&mut self, row: f32, column: f32) -> TestResult<Point<Pixels>> {
        let content = self.content()?;
        let offset = self.offset()?;
        Ok(gpui::point(
            content.origin.x + px(column * CHAR + 1.0),
            content.origin.y + px(row * LINE + LINE / 2.0) - offset,
        ))
    }
}

#[test]
fn up_and_down_keep_the_goal_x_across_a_short_row() -> TestResult {
    let mut app = TestAppContext::single();
    // Rows 0..8, 9..11 and 12..20; the caret starts at the end of the text.
    let mut field = harness(
        &mut app,
        input("abcdefgh\nab\nabcdefgh", 200.0, InputEnter::Newline, None)?,
    )?;
    assert_eq!(field.head()?, 20);
    field.keys("up");
    assert_eq!(field.head()?, 11, "the short row clamps to its end");
    field.keys("up");
    assert_eq!(field.head()?, 8, "the goal x, not the short row's x");
    field.keys("down");
    assert_eq!(field.head()?, 11);
    field.keys("down");
    assert_eq!(field.head()?, 20);
    field.keys("shift-up shift-up");
    assert_eq!(field.selection()?, (20, 8), "Shift extends from the anchor");
    Ok(())
}

#[test]
fn typing_and_a_js_acknowledgement_drop_the_goal() -> TestResult {
    let mut app = TestAppContext::single();
    let text = "abcdefgh\nab\nabcdefgh";
    let mut props = input(text, 200.0, InputEnter::Newline, None)?;
    props.value = Some(std::mem::take(&mut props.default_value));
    let mut field = harness(&mut app, props)?;
    field.keys("up");
    assert_eq!(field.head()?, 11);
    // Typing makes a new revision: the next Up starts from the typed caret's x.
    field.cx.simulate_input("x");
    field.redraw();
    assert_eq!(field.head()?, 12);
    field.keys("up");
    assert_eq!(field.head()?, 3, "x of `abx|`, not the old goal (byte 8)");
    // Back to `abx|` with a goal of 3 glyphs, then an acknowledgement of the same
    // state from JS: its revision drops the goal too.
    field.keys("cmd-down up");
    assert_eq!(field.head()?, 12);
    field.keys("left");
    assert_eq!(field.head()?, 11);
    field.keys("up");
    assert_eq!(field.head()?, 2);
    field.keys("down");
    assert_eq!(field.head()?, 11, "the goal of 2 glyphs holds");
    // JS moves the caret to `a|bx` (an exact echo would be a no-op).
    let revision = field.revision()?;
    field.commit(vec![Op::SetInputState(InputStateRequest::new(
        id(INPUT),
        revision,
        None,
        Some(TextSelection {
            anchor: Utf16Offset(10),
            head: Utf16Offset(10),
        }),
    )?)])?;
    assert_eq!(field.revision()?, revision + 1);
    field.keys("down");
    assert_eq!(
        field.head()?,
        14,
        "x of `a|bx` (1 glyph), not the goal of 2"
    );
    Ok(())
}

#[test]
fn up_on_the_first_row_goes_to_the_start_and_down_on_the_last_to_the_end() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(
        &mut app,
        input("abc\ndef", 200.0, InputEnter::Newline, None)?,
    )?;
    field.keys("cmd-up right up");
    assert_eq!(field.head()?, 0);
    field.keys("cmd-down left down");
    assert_eq!(field.head()?, 7);
    // At either end the move changes nothing and stays consumed.
    field.keys("down");
    assert_eq!(field.head()?, 7);
    Ok(())
}

#[test]
fn end_at_a_soft_wrap_draws_upstream_and_line_edges_follow_that_row() -> TestResult {
    let mut app = TestAppContext::single();
    // The 60-point wrap width holds 10 glyphs: rows `abcde ` (0..6) and `fghij`.
    let mut field = harness(
        &mut app,
        input("abcde fghij", 61.0, InputEnter::Newline, None)?,
    )?;
    let content = field.content()?;
    field.keys("cmd-up end");
    assert_eq!(field.head()?, 6);
    let caret = field.caret()?;
    assert_eq!(
        caret.origin.y, content.origin.y,
        "End keeps the caret on row 0"
    );
    assert_eq!(caret.origin.x, content.origin.x + px(6.0 * CHAR));
    // Cmd+Left from the upstream caret goes to row 0's start, not row 1's (6).
    field.keys("cmd-left");
    assert_eq!(field.head()?, 0);
    field.keys("cmd-right");
    assert_eq!(field.head()?, 6);
    // Typing at the upper row's end inserts at its last byte; the new revision
    // draws downstream again.
    field.cx.simulate_input("x");
    field.redraw();
    assert_eq!(field.text()?, "abcde xfghij");
    assert_eq!(field.head()?, 7);
    let caret = field.caret()?;
    assert_eq!(caret.origin.y, content.origin.y + px(LINE));
    assert_eq!(caret.origin.x, content.origin.x + px(CHAR));
    // Home and End are the same visual-line edges; Shift extends.
    field.keys("home");
    assert_eq!(field.head()?, 6);
    field.keys("shift-end");
    assert_eq!(field.selection()?, (6, 12));
    Ok(())
}

#[test]
fn a_click_past_a_wrapped_rows_end_draws_the_caret_on_that_row() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(
        &mut app,
        input("abcde fghij", 61.0, InputEnter::Newline, None)?,
    )?;
    let content = field.content()?;
    let point = field.at(0.0, 9.0)?;
    field.cx.simulate_click(point, Modifiers::default());
    field.redraw();
    assert_eq!(field.head()?, 6);
    assert_eq!(field.caret()?.origin.y, content.origin.y);
    // A click at the same byte on row 1 draws downstream.
    let point = field.at(1.0, 0.0)?;
    field.cx.simulate_click(point, Modifiers::default());
    field.redraw();
    assert_eq!(field.head()?, 6);
    assert_eq!(field.caret()?.origin.y, content.origin.y + px(LINE));
    // Shift-click extends from the anchor.
    let point = field.at(1.0, 3.0)?;
    field.cx.simulate_click(point, Modifiers::shift());
    field.redraw();
    assert_eq!(field.selection()?, (6, 9));
    Ok(())
}

#[test]
fn option_up_and_down_walk_paragraphs() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(
        &mut app,
        input("ab\ncd\nef", 200.0, InputEnter::Newline, None)?,
    )?;
    field.keys("up left");
    assert_eq!(field.head()?, 4);
    let mut stops = Vec::new();
    for key in [
        "alt-up", "alt-up", "alt-up", "alt-down", "alt-down", "alt-down",
    ] {
        field.keys(key);
        stops.push(field.head()?);
    }
    assert_eq!(stops, [3, 0, 0, 2, 5, 8]);
    field.keys("alt-shift-up");
    assert_eq!(field.selection()?, (8, 6));
    Ok(())
}

#[test]
fn page_down_moves_the_caret_and_the_offset_by_the_viewport_less_one_row() -> TestResult {
    let mut app = TestAppContext::single();
    // Four 20-point rows show; a page is three rows. Row `r` starts at byte 3r.
    let mut field = harness(
        &mut app,
        input(&lines(20), 200.0, InputEnter::Newline, Some(4))?,
    )?;
    field.keys("cmd-up right");
    assert_eq!((field.head()?, field.offset()?), (1, px(0.0)));
    field.keys("pagedown");
    assert_eq!((field.head()?, field.offset()?), (10, px(3.0 * LINE)));
    field.keys("pagedown");
    assert_eq!((field.head()?, field.offset()?), (19, px(6.0 * LINE)));
    field.keys("pageup");
    assert_eq!((field.head()?, field.offset()?), (10, px(3.0 * LINE)));
    field.keys("shift-pagedown");
    assert_eq!(field.selection()?, (10, 19));
    // Short of a page from the end the caret goes to the end; the offset clamps.
    field.keys("cmd-down pageup pageup pageup pageup pageup pageup pagedown pagedown");
    field.keys("pagedown pagedown pagedown pagedown pagedown");
    assert_eq!(field.head()?, field.text()?.len());
    assert_eq!(field.offset()?, px(16.0 * LINE));
    Ok(())
}

#[test]
fn cmd_backspace_on_a_wrapped_row_deletes_only_that_rows_prefix() -> TestResult {
    let mut app = TestAppContext::single();
    // Rows `abcde ` (0..6), `fghij ` (6..12) and `klmno`.
    let mut field = harness(
        &mut app,
        input("abcde fghij klmno", 61.0, InputEnter::Newline, None)?,
    )?;
    field.keys("cmd-up down right right right");
    assert_eq!(field.head()?, 9);
    field.keys("cmd-backspace");
    assert_eq!(field.text()?, "abcde ij klmno");
    assert_eq!(field.head()?, 6);
    // The text rewraps to `abcde ij ` (0..9) and `klmno`; from the middle of row 0
    // it deletes to that row's start.
    field.keys("cmd-backspace");
    assert_eq!(field.text()?, "ij klmno");
    field.keys("cmd-z cmd-z");
    assert_eq!(field.text()?, "abcde fghij klmno");
    // Like TextEdit, a soft-wrap row start refuses deletion without a snapshot.
    field.keys("cmd-down cmd-left");
    assert_eq!(field.head()?, 12);
    field.take_events();
    let revision = field.revision()?;
    field.keys("cmd-backspace");
    assert_eq!(field.text()?, "abcde fghij klmno");
    assert_eq!(field.head()?, 12);
    assert_eq!(field.revision()?, revision);
    assert_eq!(field.take_events(), (0, false));
    // A selection is deleted whole.
    field.keys("cmd-up shift-right shift-right cmd-backspace");
    assert_eq!(field.text()?, "cde fghij klmno");
    Ok(())
}

#[test]
fn cmd_backspace_at_a_paragraph_start_preserves_the_lf_and_posts_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(
        &mut app,
        input("first\nsecond", 200.0, InputEnter::Newline, None)?,
    )?;
    field.keys("cmd-left");
    assert_eq!(field.head()?, 6);
    field.take_events();
    let revision = field.revision()?;
    field.keys("cmd-backspace");
    assert_eq!(field.text()?, "first\nsecond");
    assert_eq!(field.selection()?, (6, 6));
    assert_eq!(field.revision()?, revision);
    assert_eq!(field.take_events(), (0, false));
    Ok(())
}

#[test]
fn newline_mode_enter_inserts_lf_and_cmd_enter_submits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(&mut app, input("ab", 200.0, InputEnter::Newline, None)?)?;
    field.keys("enter");
    assert_eq!(field.text()?, "ab\n");
    assert_eq!(field.take_events(), (0, true));
    field.keys("shift-enter alt-enter");
    assert_eq!(field.text()?, "ab\n\n\n");
    assert_eq!(field.take_events(), (0, true));
    field.keys("cmd-enter");
    assert_eq!(field.text()?, "ab\n\n\n");
    assert_eq!(field.take_events(), (1, false));
    Ok(())
}

#[test]
fn submit_mode_enter_submits_and_shift_or_option_enter_inserts_lf() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(&mut app, input("ab", 200.0, InputEnter::Submit, None)?)?;
    field.keys("enter");
    assert_eq!(field.text()?, "ab");
    assert_eq!(field.take_events(), (1, false));
    field.keys("shift-enter");
    assert_eq!(field.text()?, "ab\n");
    assert_eq!(field.take_events(), (0, true));
    field.keys("alt-enter");
    assert_eq!(field.text()?, "ab\n\n");
    assert_eq!(field.take_events(), (0, true));
    field.keys("cmd-enter");
    assert_eq!(field.text()?, "ab\n\n");
    assert_eq!(field.take_events(), (1, false));
    Ok(())
}

#[test]
fn read_only_inputs_refuse_a_newline() -> TestResult {
    let mut app = TestAppContext::single();
    for enter in [InputEnter::Newline, InputEnter::Submit] {
        let mut props = input("ab", 200.0, enter, None)?;
        props.editable = false;
        let mut field = harness(&mut app, props)?;
        field.keys("enter shift-enter alt-enter");
        assert_eq!(field.text()?, "ab");
        let submits = usize::from(enter == InputEnter::Submit);
        assert_eq!(field.take_events(), (submits, false));
        // Moves still work in a read-only field.
        field.keys("cmd-up");
        assert_eq!(field.head()?, 0);
    }
    Ok(())
}

#[test]
fn a_drag_selects_into_rows_scrolled_out_of_view() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = harness(
        &mut app,
        input(&lines(20), 200.0, InputEnter::Newline, Some(4))?,
    )?;
    field.keys("cmd-up");
    assert_eq!(field.offset()?, px(0.0));
    let start = field.at(1.0, 0.0)?;
    field
        .cx
        .simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    assert_eq!(field.head()?, 3);
    // Row 6 is two rows below the four-row viewport: no row there is painted.
    let below = field.at(6.0, 1.0)?;
    field
        .cx
        .simulate_mouse_move(below, Some(MouseButton::Left), Modifiers::default());
    assert_eq!(field.selection()?, (3, 19));
    field.redraw();
    assert!(field.offset()? > px(0.0), "drag move reveals its head row");
    let caret = field.caret()?;
    let content = field.content()?;
    assert!(caret.origin.y >= content.origin.y);
    assert!(caret.bottom() <= content.bottom());
    // Quiet redraws do not advance the viewport while the pointer stays still.
    let offset = field.offset()?;
    field.redraw();
    assert_eq!(field.offset()?, offset);
    field
        .cx
        .simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
    field.redraw();
    // Scrolled to row 16, a drag above the viewport reaches row 14 the same way.
    field.keys("cmd-down");
    let offset = field.offset()?;
    assert_eq!(offset, px(16.0 * LINE));
    let start = field.at(17.0, 0.0)?;
    field
        .cx
        .simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    let above = field.at(14.0, 0.0)?;
    assert!(above.y < field.content()?.origin.y);
    field
        .cx
        .simulate_mouse_move(above, Some(MouseButton::Left), Modifiers::default());
    field
        .cx
        .simulate_mouse_up(above, MouseButton::Left, Modifiers::default());
    assert_eq!(field.selection()?, (58, 46));
    Ok(())
}

#[test]
fn single_line_inputs_keep_their_key_meanings() {
    let plain = Modifiers::default();
    for key in ["up", "down", "pageup", "pagedown"] {
        assert_eq!(key_action(key, plain), None, "{key}");
        assert_eq!(key_action(key, Modifiers::alt()), None, "alt-{key}");
    }
    assert_eq!(key_action("enter", plain), Some(KeyAction::Submit));
    assert_eq!(key_action("enter", Modifiers::alt()), None);
    assert_eq!(key_action("enter", Modifiers::command()), None);
    assert_eq!(
        key_action("home", plain),
        Some(KeyAction::Edit(EditCommand::Home { extend: false }))
    );
    assert_eq!(
        key_action("backspace", Modifiers::command()),
        Some(KeyAction::Edit(EditCommand::BackspaceToStart))
    );
    // Keys multiline does not take keep the single-line meaning.
    for (key, modifiers) in [
        ("left", plain),
        ("a", Modifiers::command()),
        ("z", Modifiers::command_shift()),
        ("left", Modifiers::alt()),
        ("tab", plain),
        ("e", Modifiers::alt()),
    ] {
        assert_eq!(
            multiline_key_action(key, modifiers, InputEnter::Newline),
            key_action(key, modifiers),
            "{key}"
        );
    }
}

#[test]
fn a_vertical_move_in_ten_thousand_paragraphs_shapes_two_rows_at_most() -> TestResult {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "",
        crate::selection_colors::TextInks::LIGHT.text,
    );
    // The caret starts at the end, far below the painted rows.
    let source = "one two three four five six seven\n".repeat(10_000) + "one two";
    let mut edit = EditState::new_with_multiline(&source, None, true)?;
    let head = source.len();
    let mut state = MultilineState::new(Multiline::new(InputEnter::Newline, 1, None)?);
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text);
    state.record(
        &edit,
        &super::multiline_tests::frame(),
        &look,
        &text,
        &mut Counters::default(),
    );
    // Materialize the chunk involved, as the first query after a scroll would.
    state.caret_plan(&edit, Motion::RowUp, 0, &look, &text);
    let shapes = state.ime_shapes;
    let lines = &mut state.indices.last_mut().ok_or("index")?.lines;
    lines.take_work();
    lines.lookup_steps.set(0);
    let plan = state
        .caret_plan(&edit, Motion::RowUp, 0, &look, &text)
        .ok_or("plan")?;
    let lines = &mut state.indices.last_mut().ok_or("index")?.lines;
    let work = lines.take_work();
    let steps = lines.lookup_steps.get();
    // Four binary searches over about 140 chunks; a scan would take thousands.
    assert!(steps <= 40, "{steps}");
    assert_eq!(work.paragraphs_wrapped, 0);
    assert!(
        state.ime_shapes - shapes <= 2,
        "{}",
        state.ime_shapes - shapes
    );
    // The last row of the paragraph above, near the same column.
    assert!(
        plan.offset < head - 7 && plan.offset > head - 7 - 34,
        "{}",
        plan.offset
    );
    eprintln!(
        "vertical move: prefix comparisons={steps}, shapes={}",
        state.ime_shapes - shapes
    );
    Ok(())
}
