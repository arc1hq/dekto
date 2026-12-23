//! A double and a triple click in a `TextInput` (txt-2, txt-3), as an `NSTextField` and an
//! `NSTextView` take them. The `AppKit` readings cited are from probes with views that were
//! never ordered onto the screen (docs/gpui/components/text-input.md, "Words and paragraphs");
//! txt-3's are from an `NSTextView` with `TextKit` 2, the one an app gets.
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

/// Past the end of a line that has text, `NSTextView` selects the line's last word, space or
/// mark; on an empty line, its break.
#[test]
fn a_double_click_past_a_line_selects_its_last_word_and_on_an_empty_line_its_break() -> TestResult {
    let mut field = Field::open(LINES, true)?;
    // Past the end of "alpha beta", close to it and far from it.
    for index in [11, 20] {
        field.series(field.at(0, index, 0.0), 2);
        assert_eq!(field.range(), (6, 10), "at {index}");
    }
    field.series(field.at(1, 16, 0.0), 2);
    assert_eq!(field.range(), (18, 22), "past \"second line\"");
    // The empty third row is the break at byte 23.
    field.series(field.at(2, 3, 0.0), 2);
    assert_eq!(field.range(), (23, 24));
    // Below the last row, the last word.
    field.series(field.origin + point(px(10.0), px(ROW * 4.5)), 2);
    assert_eq!(field.range(), (24, 28));

    let mut field = Field::open("stop.\nspace \nx", true)?;
    field.series(field.at(0, 9, 0.0), 2);
    assert_eq!(field.range(), (4, 5), "a line that ends in a full stop");
    field.series(field.at(1, 9, 0.0), 2);
    assert_eq!(field.range(), (11, 12), "a line that ends in a space");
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
        // Shift extends from the boundary nearest the pointer, so the right half of alpha's
        // last letter stops after alpha (txt-3; txt-2's S11, read with `TextKit` 1, took it in).
        field.series(field.at(0, 7, 0.5), 2);
        field.clicks(field.at(0, 4, 0.9), 1, SHIFT);
        assert_eq!(field.range(), (5, 10), "multiline: {multiline}");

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

/// A drag or Shift-click after a double click reaches, from the boundary nearest the pointer,
/// the word edge on its side: the near half of a one-character word stops before it, the far
/// half takes it in, and a word's own letters take all of it. Every case is the probe's.
#[test]
fn a_word_drag_or_shift_click_reaches_the_word_edge_nearest_the_pointer() -> TestResult {
    // "beta" 0..4, ", " 4..6, "gamma" 6..11, a space, "x:y" 12..15.
    const TEXT: &str = "beta, gamma x:y";
    let forward = [
        ("the left half of the colon", 13, 0.2, (0, 13)),
        ("the right half of the colon", 13, 0.8, (0, 14)),
        ("the left half of the space", 11, 0.2, (0, 11)),
        ("the right half of the space", 11, 0.8, (0, 12)),
        ("the left half of gamma's first letter", 6, 0.2, (0, 6)),
        ("the right half of gamma's last letter", 10, 0.9, (0, 11)),
    ];
    let backward = [
        ("the right half of the comma", 4, 0.8, (5, 11)),
        ("the left half of the comma", 4, 0.2, (4, 11)),
        ("the right half of beta's last letter", 3, 0.9, (4, 11)),
        ("the left half of beta's first letter", 0, 0.2, (0, 11)),
    ];
    for multiline in [false, true] {
        for (word, cases) in [(1, &forward[..]), (8, &backward[..])] {
            for &(case, index, fraction, expected) in cases {
                let mut field = Field::open(TEXT, multiline)?;
                let start = field.at(0, word, 0.5);
                field.series(start, 2);
                field.clicks(field.at(0, index, fraction), 1, SHIFT);
                assert_eq!(
                    field.range(),
                    expected,
                    "Shift, {case}, multiline: {multiline}"
                );

                field.series(start, 1);
                field.window.press_with(start, 2, PLAIN, MouseButton::Left);
                field.window.drag(field.at(0, index, fraction));
                assert_eq!(
                    field.range(),
                    expected,
                    "drag, {case}, multiline: {multiline}"
                );
                field.window.release(field.at(0, index, fraction));
            }
        }
    }
    Ok(())
}

/// Past a line's end the boundary is the line's break and on an empty line its start, so a
/// word drag or Shift-click there stops at it, either way; only the double click itself
/// takes the last word there.
#[test]
fn a_word_drag_to_a_line_end_or_an_empty_line_stops_at_its_break() -> TestResult {
    let mut field = Field::open(LINES, true)?;
    let empty = field.at(2, 3, 0.0);
    let past_second = field.at(1, 16, 0.0);
    for (case, from, to, expected) in [
        (
            "from alpha down to the empty line",
            field.at(0, 2, 0.5),
            empty,
            (0, 23),
        ),
        (
            "from past alpha beta down past second line",
            field.at(0, 14, 0.0),
            past_second,
            (6, 22),
        ),
        (
            "from last up past second line",
            field.at(3, 2, 0.5),
            past_second,
            (28, 22),
        ),
        (
            "from last up to the empty line",
            field.at(3, 2, 0.5),
            empty,
            (28, 23),
        ),
        (
            "from past second line up past alpha beta",
            past_second,
            field.at(0, 14, 0.0),
            (22, 10),
        ),
    ] {
        field.series(from, 1);
        field.window.press_with(from, 2, PLAIN, MouseButton::Left);
        field.window.drag(to);
        assert_eq!(field.selection(), expected, "{case}");
        field.window.release(to);
    }
    field.series(field.at(0, 7, 0.5), 2);
    field.clicks(empty, 1, SHIFT);
    assert_eq!(field.range(), (6, 23), "Shift-click on the empty line");
    Ok(())
}

impl Field {
    /// The selection bands the latest frame painted, left edge and width relative to the
    /// field's origin, top to bottom.
    fn bands(&mut self) -> Vec<(f32, f32)> {
        let origin = self.origin;
        self.window
            .read_with(|surface, _| surface.renderer.painted_multiline_selection(id(FIELD)))
            .map_or_else(Vec::new, |painted| {
                painted
                    .selection
                    .iter()
                    .map(|band| {
                        (
                            f32::from(band.origin.x - origin.x),
                            f32::from(band.size.width),
                        )
                    })
                    .collect()
            })
    }

    fn scroll_x(&mut self) -> f32 {
        self.window
            .read_with(|surface, _| surface.renderer.painted_input(id(FIELD)))
            .map_or(f32::NAN, |painted| f32::from(painted.scroll))
    }

    fn scroll_y(&mut self) -> f32 {
        self.window
            .read_with(|surface, _| surface.renderer.scroll_offset(id(FIELD)))
            .map_or(f32::NAN, |offset| f32::from(offset.y))
    }
}

/// A selection band reaches the field's right edge exactly when the selection runs past its
/// row's end: an empty line whose break is selected gets a full-width band, and a row
/// selected only to its end, the last row or a row up to its wrap, one over its text.
#[test]
fn a_band_reaches_the_edge_only_where_the_selection_runs_past_its_row() -> TestResult {
    let mut field = Field::open(LINES, true)?;
    let close = |actual: f32, expected: f32| (actual - expected).abs() < 0.5;
    // All of it: a double click on alpha, then a Shift-click below the last row.
    field.series(field.at(0, 2, 0.5), 2);
    field.clicks(field.origin + point(px(10.0), px(ROW * 4.5)), 1, SHIFT);
    assert_eq!(field.range(), (0, LINES.len()));
    let bands = field.bands();
    assert_eq!(bands.len(), 4, "{bands:?}");
    let edge = bands[0].1;
    assert!(edge > GLYPH * 11.0, "{bands:?}");
    for band in &bands[..3] {
        assert!(close(band.0, 0.0) && close(band.1, edge), "{bands:?}");
    }
    assert!(
        close(bands[3].1, GLYPH * 4.0),
        "the last row has no break: {bands:?}"
    );
    // The empty line's break alone.
    field.series(field.at(2, 0, 0.5), 2);
    let bands = field.bands();
    assert!(bands.len() == 1 && close(bands[0].1, edge), "{bands:?}");
    // A selection that ends where a line starts paints nothing on that line.
    field.series(field.at(1, 3, 0.5), 3);
    let bands = field.bands();
    assert!(
        bands.len() == 1 && close(bands[0].0, 0.0) && close(bands[0].1, edge),
        "{bands:?}"
    );
    // "last", the text's last row, selected whole.
    field.series(field.at(3, 1, 0.5), 2);
    let bands = field.bands();
    assert!(
        bands.len() == 1 && close(bands[0].1, GLYPH * 4.0),
        "{bands:?}"
    );

    // A row that wraps, selected up to its wrap and then past it.
    let mut field = Field::open("aaaaaaaaaaaaaaaaaaaa bbbb", true)?;
    field.series(field.at(0, 3, 0.5), 2);
    field.clicks(field.at(0, 22, 0.9), 1, SHIFT);
    assert_eq!(field.range(), (0, 21));
    let bands = field.bands();
    assert!(
        bands.len() == 1 && close(bands[0].1, GLYPH * 21.0),
        "{bands:?}"
    );
    field.clicks(field.at(1, 1, 0.5), 1, SHIFT);
    let bands = field.bands();
    assert!(bands.len() == 2 && close(bands[0].1, edge), "{bands:?}");
    Ok(())
}

/// A double or triple click selects where the user looks, so a field scrolls nothing for
/// it, as `NSTextField` and `NSTextView` do; a key then reveals the head again.
#[test]
fn a_double_or_triple_click_scrolls_nothing() -> TestResult {
    const LONG: &str = "one two three four five six seven eight nine ten eleven twelve";
    for (secure, clicks) in [(false, 3), (true, 2)] {
        let mut field = Field::with(LONG, false, |props| props.secure = secure)?;
        field.series(field.at(0, 1, 0.5), clicks);
        assert_eq!(field.range(), (0, LONG.len()), "secure: {secure}");
        assert!(field.scroll_x() <= 0.0, "secure: {secure}");
        field.window.key("right");
        assert!(field.scroll_x() > 0.0, "secure: {secure}");
    }
    // Five rows show and the field scrolls; the paragraph on the fifth runs on below them.
    let text = format!("a\nb\nc\nd\n{}\nz", "word ".repeat(30));
    let capped = Multiline::new(dekto_core::InputEnter::default(), 5, Some(5))?;
    let mut field = Field::with(&text, true, |props| props.multiline = Some(capped))?;
    field.series(field.at(4, 1, 0.5), 3);
    assert_eq!(field.range(), (8, text.len() - 1));
    assert!(field.scroll_y() <= 0.0);
    field.series(field.at(4, 1, 0.5), 2);
    field.window.key("down");
    assert!(field.scroll_y() > 0.0);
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
