//! A double and a triple click in a `TextInput` (txt-2), as an `NSTextField` and an
//! `NSTextView` take them. The `AppKit` readings cited are from a probe with views that were
//! never ordered onto the screen (docs/gpui/components/text-input.md, "Words and paragraphs").
//! GPUI's test shaper draws every scalar here 8.4 points wide.
use super::support::{COMMAND, PLAIN, TestWindow};
use super::{fixtures::*, *};
use dekto_core::{
    Combobox, Multiline, NonNegative, Patch, PropsPatch, TextInputPatch, TextInputProps, editing,
};
use gpui::{Modifiers, Pixels, Point};

/// A plain View at the window's top-left corner that takes no press.
const PAGE: u64 = 65_536;
const FIELD: u64 = 65_537;
/// What the single-line cases type.
const LINE: &str = "alpha beta, gamma.delta";
/// What the multiline cases type: rows of 20 points, the third one empty.
const LINES: &str = "alpha beta\nsecond line\n\nlast";
const GLYPH: f32 = 8.4;
const ROW: f32 = 20.0;
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..PLAIN
};

/// A field 200 points wide holding `text`, multiline with five rows, after `configure`.
fn page(
    text: &str,
    multiline: bool,
    configure: impl FnOnce(&mut TextInputProps),
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut props = TextInputProps {
        default_value: text.into(),
        change_text: true,
        multiline: multiline
            .then(|| Multiline::new(dekto_core::InputEnter::default(), 5, None))
            .transpose()?,
        ..TextInputProps::default()
    };
    props.props.style.width = Some(points(200.0));
    props.props.style.line_height = Some(NonNegative::new(f64::from(ROW))?);
    configure(&mut props);
    Ok(vec![
        view(PAGE, styled(sized(400.0, 300.0))),
        append(0, PAGE),
        Op::Create {
            id: id(FIELD),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(PAGE, FIELD),
    ])
}

struct Field {
    window: TestWindow,
    origin: Point<Pixels>,
}

impl Field {
    fn open(text: &str, multiline: bool) -> Result<Self, Box<dyn Error>> {
        Self::with(text, multiline, |_| {})
    }

    fn with(
        text: &str,
        multiline: bool,
        configure: impl FnOnce(&mut TextInputProps),
    ) -> Result<Self, Box<dyn Error>> {
        let mut window = TestWindow::committed(page(text, multiline, configure)?)?;
        let origin = window.bounds(FIELD)?.origin;
        Ok(Self { window, origin })
    }

    /// The point `fraction` across scalar `index` of row `row`.
    fn at(&self, row: usize, index: usize, fraction: f32) -> Point<Pixels> {
        #[expect(clippy::cast_precision_loss, reason = "small test indices")]
        let (row, index) = (row as f32, index as f32);
        self.origin + point(px(GLYPH * (index + fraction)), px(ROW * (row + 0.5)))
    }

    /// A press and release of `clicks` at `at`, as the second or third of a series.
    fn clicks(&mut self, at: Point<Pixels>, clicks: usize, modifiers: Modifiers) {
        self.window
            .press_with(at, clicks, modifiers, MouseButton::Left);
        self.window.release(at);
    }

    /// A whole series of `clicks` presses at `at`, as the platform counts them.
    fn series(&mut self, at: Point<Pixels>, clicks: usize) {
        for count in 1..=clicks {
            self.clicks(at, count, PLAIN);
        }
    }

    fn selection(&mut self) -> (usize, usize) {
        self.window
            .read_with(|surface, cx| {
                surface
                    .tree(cx)
                    .edit_state(id(FIELD))
                    .map(editing::EditState::selection)
            })
            .map_or((usize::MAX, usize::MAX), |selection| {
                (selection.anchor.0, selection.head.0)
            })
    }

    fn range(&mut self) -> (usize, usize) {
        let (anchor, head) = self.selection();
        (anchor.min(head), anchor.max(head))
    }

    /// How many `change_text` events the surface posted since the last call.
    fn changes(&mut self) -> usize {
        self.window
            .take_events()
            .iter()
            .filter(|event| matches!(event.kind, EventKind::ChangeText(_)))
            .count()
    }
}

#[test]
fn a_single_click_lands_where_the_cases_below_expect() -> TestResult {
    for multiline in [false, true] {
        let mut field = Field::open(LINE, multiline)?;
        for index in [0, 6, 12, 22] {
            field.series(field.at(0, index, 0.1), 1);
            assert_eq!(field.range(), (index, index), "multiline: {multiline}");
        }
    }
    Ok(())
}

/// The ranges are the probe's for "alpha beta, gamma.delta" in `NSTextView` and
/// `NSTextField` alike.
#[test]
fn a_double_click_selects_the_word_under_the_pointer() -> TestResult {
    let cases = [
        ("on beta", 7, 0.25, (6, 10)),
        ("the right half of beta's last letter", 9, 0.9, (6, 10)),
        ("the left half of the comma", 10, 0.1, (10, 11)),
        ("the space after the comma", 11, 0.5, (11, 12)),
        ("the full stop between two words", 17, 0.5, (12, 23)),
        ("past the end of the text", 23, 0.5, (12, 23)),
    ];
    for multiline in [false, true] {
        for (case, index, fraction, expected) in cases {
            let mut field = Field::open(LINE, multiline)?;
            let at = field.at(0, index, fraction);
            field.clicks(at, 1, PLAIN);
            field.changes();
            field.clicks(at, 2, PLAIN);
            assert_eq!(field.range(), expected, "{case}, multiline: {multiline}");
            assert_eq!(field.changes(), 1, "{case}, multiline: {multiline}");
            // The same series again selects the same word and tells JS nothing.
            field.series(at, 2);
            field.changes();
            field.clicks(at, 2, PLAIN);
            assert_eq!(field.changes(), 0, "{case}, multiline: {multiline}");
        }
    }
    Ok(())
}

#[test]
fn a_double_click_on_a_line_break_or_an_empty_line_selects_the_break() -> TestResult {
    let mut field = Field::open(LINES, true)?;
    // Past the end of "alpha beta", whose break is byte 10.
    field.series(field.at(0, 15, 0.0), 2);
    assert_eq!(field.range(), (10, 11));
    // The empty third row is the break at byte 23.
    field.series(field.at(2, 3, 0.0), 2);
    assert_eq!(field.range(), (23, 24));
    // Below the last row, the last word.
    field.series(field.origin + point(px(10.0), px(ROW * 4.5)), 2);
    assert_eq!(field.range(), (24, 28));
    Ok(())
}

/// A row that wraps ends with the space it wrapped at, which a double-click past the row's
/// end selects, as in `NSTextView`.
#[test]
fn a_double_click_past_a_soft_wrapped_row_selects_its_last_space() -> TestResult {
    // 200 points hold 23 scalars, so "aaaaaaaaaaaaaaaaaaaa " wraps after its space.
    let mut field = Field::open("aaaaaaaaaaaaaaaaaaaa bbbb", true)?;
    field.series(field.at(1, 0, 0.1), 1);
    assert_eq!(field.range(), (21, 21), "the second row starts at bbbb");
    field.series(field.at(0, 22, 0.9), 2);
    assert_eq!(field.range(), (20, 21));
    Ok(())
}

/// The probe's drags: from beta to gamma, from gamma back to alpha, and within gamma.
#[test]
fn a_drag_after_a_double_click_extends_by_whole_words_both_ways() -> TestResult {
    for multiline in [false, true] {
        let mut field = Field::open(LINE, multiline)?;
        let beta = field.at(0, 7, 0.5);
        field.clicks(beta, 1, PLAIN);
        field.window.press_with(beta, 2, PLAIN, MouseButton::Left);
        field.changes();
        field.window.drag(field.at(0, 15, 0.5));
        assert_eq!(field.selection(), (6, 23), "multiline: {multiline}");
        assert_eq!(field.changes(), 1);
        // Within the same word nothing changes, and JS hears nothing.
        field.window.drag(field.at(0, 19, 0.5));
        assert_eq!(field.changes(), 0);
        field.window.drag(field.at(0, 2, 0.5));
        assert_eq!(field.selection(), (10, 0), "multiline: {multiline}");
        field.window.drag(field.at(0, 8, 0.5));
        assert_eq!(field.selection(), (6, 10), "multiline: {multiline}");
        field.window.release(field.at(0, 8, 0.5));

        let gamma = field.at(0, 15, 0.5);
        field.clicks(gamma, 1, PLAIN);
        field.window.press_with(gamma, 2, PLAIN, MouseButton::Left);
        field.window.drag(field.at(0, 14, 0.5));
        assert_eq!(field.range(), (12, 23), "multiline: {multiline}");
        field.window.drag(field.at(0, 2, 0.5));
        assert_eq!(field.selection(), (23, 0), "multiline: {multiline}");
        field.window.release(field.at(0, 2, 0.5));
    }
    Ok(())
}

#[test]
fn a_triple_click_selects_the_paragraph_with_its_break_or_a_whole_line() -> TestResult {
    let mut field = Field::open(LINES, true)?;
    // On the empty row the word and the paragraph are both its break, so JS hears nothing.
    for (row, index, expected, changes) in
        [(0, 7, (0, 11), 1), (1, 8, (11, 23), 1), (2, 0, (23, 24), 0)]
    {
        let at = field.at(row, index, 0.5);
        field.series(at, 2);
        field.changes();
        field.clicks(at, 3, PLAIN);
        assert_eq!(field.range(), expected, "row {row}");
        assert_eq!(field.changes(), changes, "row {row}");
    }
    field.series(field.at(3, 2, 0.5), 3);
    assert_eq!(field.range(), (24, 28), "the last paragraph has no break");
    // A fourth click is a triple click too.
    field.series(field.at(1, 8, 0.5), 4);
    assert_eq!(field.range(), (11, 23));

    let mut field = Field::open(LINE, false)?;
    field.series(field.at(0, 7, 0.5), 3);
    assert_eq!(field.range(), (0, LINE.len()));
    Ok(())
}

#[test]
fn a_drag_after_a_triple_click_extends_by_paragraphs() -> TestResult {
    let mut field = Field::open(LINES, true)?;
    let line = field.at(1, 8, 0.5);
    field.series(line, 2);
    field.window.press_with(line, 3, PLAIN, MouseButton::Left);
    field.window.drag(field.at(0, 3, 0.5));
    assert_eq!(field.selection(), (23, 0));
    field.window.drag(field.at(3, 1, 0.5));
    assert_eq!(field.selection(), (11, 28));
    field.window.release(field.at(3, 1, 0.5));
    Ok(())
}

/// `NSTextView` extends a selection that a double or triple click made by the same unit for
/// a Shift-click, until something else sets the selection (the probe's S1, S2, S5 and S7).
#[test]
fn a_shift_click_after_a_double_or_triple_click_extends_by_that_unit() -> TestResult {
    for multiline in [false, true] {
        let mut field = Field::open(LINE, multiline)?;
        field.series(field.at(0, 7, 0.5), 2);
        field.changes();
        field.clicks(field.at(0, 15, 0.5), 1, SHIFT);
        assert_eq!(field.selection(), (6, 23), "multiline: {multiline}");
        assert_eq!(field.changes(), 1);
        // Inside the selection's last word it stays.
        field.clicks(field.at(0, 20, 0.5), 1, SHIFT);
        assert_eq!(field.selection(), (6, 23), "multiline: {multiline}");
        assert_eq!(field.changes(), 0);

        field.series(field.at(0, 7, 0.5), 2);
        field.clicks(field.at(0, 2, 0.5), 1, SHIFT);
        assert_eq!(field.range(), (0, 10), "multiline: {multiline}");
        // The word is the one under the pointer, as for the double click (S11).
        field.series(field.at(0, 7, 0.5), 2);
        field.clicks(field.at(0, 4, 0.9), 1, SHIFT);
        assert_eq!(field.range(), (0, 10), "multiline: {multiline}");

        // After a key moved the caret, Shift extends by characters from it.
        field.series(field.at(0, 7, 0.5), 2);
        field.window.key("right");
        field.clicks(field.at(0, 15, 0.5), 1, SHIFT);
        assert_eq!(field.selection(), (10, 15), "multiline: {multiline}");
    }
    let mut field = Field::open(LINES, true)?;
    field.series(field.at(1, 8, 0.5), 3);
    field.clicks(field.at(3, 2, 0.5), 1, SHIFT);
    assert_eq!(field.selection(), (11, 28));
    Ok(())
}

/// `NSSecureTextField` shows no word in its bullets: every double or triple click, its
/// drag and a Shift-click after it select the whole text.
#[test]
fn a_password_field_selects_all_of_it_for_a_double_click() -> TestResult {
    for clicks in [2, 3] {
        let mut field = Field::with(LINE, false, |props| props.secure = true)?;
        field.series(field.at(0, 7, 0.5), clicks);
        assert_eq!(field.range(), (0, LINE.len()), "clicks: {clicks}");
        field
            .window
            .press_with(field.at(0, 7, 0.5), clicks, PLAIN, MouseButton::Left);
        field.window.drag(field.at(0, 15, 0.5));
        assert_eq!(field.range(), (0, LINE.len()), "clicks: {clicks}");
        field.window.release(field.at(0, 15, 0.5));
        field.clicks(field.at(0, 3, 0.5), 1, SHIFT);
        assert_eq!(field.range(), (0, LINE.len()), "clicks: {clicks}");
    }
    Ok(())
}

/// A field that becomes a password after a double-click shows no words: Shift then extends
/// to all of it.
#[test]
fn a_shift_click_in_a_field_that_became_a_password_selects_all_of_it() -> TestResult {
    let mut field = Field::open(LINE, false)?;
    field.series(field.at(0, 7, 0.5), 2);
    assert_eq!(field.range(), (6, 10));
    field.window.commit(vec![secure(true)])?;
    field.window.redraw();
    field.clicks(field.at(0, 15, 0.5), 1, SHIFT);
    assert_eq!(field.range(), (0, LINE.len()));
    // A word drag that the toggle meets selects all of it too.
    let mut field = Field::open(LINE, false)?;
    let beta = field.at(0, 7, 0.5);
    field.clicks(beta, 1, PLAIN);
    field.window.press_with(beta, 2, PLAIN, MouseButton::Left);
    field.window.commit(vec![secure(true)])?;
    field.window.redraw();
    field.window.drag(field.at(0, 15, 0.5));
    assert_eq!(field.range(), (0, LINE.len()));
    field.window.release(field.at(0, 15, 0.5));
    Ok(())
}

fn secure(secure: bool) -> Op {
    Op::Patch {
        id: id(FIELD),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                secure: Patch::Set(secure),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }
}

/// The first click of a double-click may be the one that focuses the field.
#[test]
fn a_double_click_on_a_field_without_the_focus_selects_a_word() -> TestResult {
    for multiline in [false, true] {
        let mut field = Field::open(LINE, multiline)?;
        assert_eq!(field.window.focus_target(), None);
        let at = field.at(0, 7, 0.5);
        field.clicks(at, 1, PLAIN);
        assert_eq!(field.window.focus_target(), Some(id(FIELD)));
        field.clicks(at, 2, PLAIN);
        assert_eq!(field.range(), (6, 10), "multiline: {multiline}");
    }
    Ok(())
}

/// A text view refuses the first click on a window behind off its selection (hue-13); the
/// second click of the pair comes to a key window and selects the word, as it does in
/// `AppKit`, where the window is key by then.
#[test]
fn a_double_click_on_a_text_view_behind_selects_a_word_with_its_second_click() -> TestResult {
    let mut field = Field::open(LINE, true)?;
    field.window.cx.deactivate_window();
    field.window.cx.run_until_parked();
    let at = field.at(0, 7, 0.5);
    field.window.press_behind(at, PLAIN);
    field.window.activate();
    field.window.release(at);
    assert_eq!(
        field.window.focus_target(),
        None,
        "the first click is refused"
    );
    field.clicks(at, 2, PLAIN);
    assert_eq!(field.range(), (6, 10));
    Ok(())
}

/// A press with Command alone held in a text view only takes the focus (prs-2), whatever
/// the click count.
#[test]
fn a_command_double_click_in_a_text_view_leaves_the_selection() -> TestResult {
    let mut field = Field::open(LINE, true)?;
    field.series(field.at(0, 2, 0.1), 1);
    for clicks in [2, 3] {
        field.clicks(field.at(0, 7, 0.5), clicks, COMMAND);
        assert_eq!(field.selection(), (2, 2), "clicks: {clicks}");
    }
    Ok(())
}

/// A `ComboBox`'s field and a `SearchField` are `TextInput`s; the combobox link changes nothing.
#[test]
fn a_double_click_selects_a_word_in_a_combobox_field() -> TestResult {
    let mut field = Field::with(LINE, false, |props| {
        props.combobox = Some(Box::new(Combobox {
            list: None,
            button: None,
        }));
    })?;
    field.series(field.at(0, 7, 0.5), 2);
    assert_eq!(field.range(), (6, 10));
    Ok(())
}

/// A key that edits the text while a word drag is held leaves words of another text; the
/// drag goes on by characters from the caret the edit left.
#[test]
fn an_edit_during_a_word_drag_goes_on_by_characters() -> TestResult {
    let mut field = Field::open(LINE, true)?;
    let gamma = field.at(0, 15, 0.5);
    field.clicks(gamma, 1, PLAIN);
    field.window.press_with(gamma, 2, PLAIN, MouseButton::Left);
    assert_eq!(field.range(), (12, 23));
    field.window.key("backspace");
    assert_eq!(field.range(), (12, 12));
    field.window.drag(field.at(0, 3, 0.5));
    assert_eq!(field.selection(), (12, 3));
    field.window.release(field.at(0, 3, 0.5));
    Ok(())
}
