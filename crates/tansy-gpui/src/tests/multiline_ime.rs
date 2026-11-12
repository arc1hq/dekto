//! Exact, bounded multiline platform queries, including the edit-to-paint interval.
use super::super::input_lines::ByteOffset as LineByte;
use super::*;
use gpui::{TestAppContext, UTF16Selection};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn setup(
    source: &str,
) -> Result<(TestAppContext, WindowTextSystem, InputState, EditState), Box<dyn std::error::Error>> {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let mut input = InputState::new();
    input.multiline = Some(MultilineState::new(tansy_core::Multiline::new(
        tansy_core::InputEnter::Newline,
        2,
        Some(4),
    )?));
    let mut edit = EditState::new_with_multiline(source, None, true)?;
    let damage = edit.take_damage();
    input
        .multiline
        .as_mut()
        .ok_or("multiline")?
        .sync(&edit, damage, &input.look, &text);
    input.record(
        &edit,
        &super::multiline_tests::frame(),
        &text,
        &mut Counters::default(),
    );
    Ok((app, text, input, edit))
}

/// These states are never scrolled, so their live offset is zero.
impl MultilineState {
    fn unscrolled_bounds(
        &mut self,
        edit: &EditState,
        range: Range<Utf16Offset>,
        look: &Look,
        text: &WindowTextSystem,
        selection: bool,
    ) -> Vec<Bounds<Pixels>> {
        self.ime_bounds(edit, range, look, text, selection, Pixels::ZERO)
    }

    fn unscrolled_index(
        &mut self,
        edit: &EditState,
        point: Point<Pixels>,
        look: &Look,
        text: &WindowTextSystem,
    ) -> Option<Utf16Offset> {
        self.ime_index(edit, point, look, text, Pixels::ZERO)
    }
}

#[test]
fn multiline_ime_first_fragment_boundaries_empty_rows_and_candidate() -> TestResult {
    let (_app, text, mut input, edit) = setup("one two three four five six seven\n\nlast")?;
    let state = input.multiline.as_mut().ok_or("multiline")?;
    let first = state.rows.first().ok_or("row")?;
    let boundary = first.range.end;
    let first_right = first.origin.x + first.line.width();
    let offset = state
        .indices
        .last()
        .ok_or("index")?
        .lines
        .utf16_for_byte(LineByte(boundary))?
        .0;
    let look = &input.look;
    let all = state.unscrolled_bounds(
        &edit,
        Utf16Offset(0)..Utf16Offset(edit.text().encode_utf16().count()),
        look,
        &text,
        true,
    );
    let first = state.unscrolled_bounds(
        &edit,
        Utf16Offset(0)..Utf16Offset(edit.text().encode_utf16().count()),
        look,
        &text,
        false,
    );
    assert_eq!(first.len(), 1);
    assert_eq!(first.first(), all.first());
    assert!(all.len() > 3);
    assert!((first.first().ok_or("first")?.right() - first_right).abs() <= px(0.5));
    let caret = state
        .unscrolled_bounds(
            &edit,
            Utf16Offset(offset)..Utf16Offset(offset),
            look,
            &text,
            false,
        )
        .into_iter()
        .next()
        .ok_or("caret")?;
    assert_eq!(caret.origin, state.rows.get(1).ok_or("second row")?.origin);
    assert_eq!(caret.size.width, px(CARET_WIDTH));
    let candidate = gpui::PlatformInputHandler::compute_ime_candidate_bounds(
        Some(0..offset + 2),
        &UTF16Selection {
            range: offset + 2..offset + 2,
            reversed: false,
        },
        |range| {
            state
                .unscrolled_bounds(
                    &edit,
                    Utf16Offset(range.start)..Utf16Offset(range.end),
                    look,
                    &text,
                    false,
                )
                .into_iter()
                .next()
        },
    )
    .ok_or("candidate")?;
    assert_eq!(candidate.origin, caret.origin);
    let empty = edit.text().find("\n\n").ok_or("empty")? + 1;
    let preceding =
        state.unscrolled_bounds(&edit, Utf16Offset(0)..Utf16Offset(empty), look, &text, true);
    assert!(
        preceding.last().ok_or("preceding")?.origin.y
            < state
                .rows
                .iter()
                .find(|row| row.range.is_empty())
                .ok_or("empty row")?
                .origin
                .y
    );

    let empty_caret = state
        .unscrolled_bounds(
            &edit,
            Utf16Offset(empty)..Utf16Offset(empty),
            look,
            &text,
            false,
        )
        .into_iter()
        .next()
        .ok_or("empty caret")?;
    assert_eq!(
        empty_caret.origin,
        state
            .rows
            .iter()
            .find(|row| row.range.is_empty())
            .ok_or("empty row")?
            .origin
    );
    Ok(())
}

#[test]
fn multiline_ime_points_round_trip_and_hostile_queries() -> TestResult {
    let (_app, text, mut input, edit) = setup("one two three four five six seven\n\n🙂last")?;
    let state = input.multiline.as_mut().ok_or("multiline")?;
    let rows: Vec<_> = state
        .rows
        .iter()
        .map(|row| (row.range.clone(), row.origin))
        .collect();
    for (range, origin) in rows {
        let expected = state
            .indices
            .last()
            .ok_or("index")?
            .lines
            .utf16_for_byte(LineByte(range.start))?
            .0;
        assert_eq!(
            state.unscrolled_index(&edit, origin, &input.look, &text),
            Some(Utf16Offset(expected))
        );
        let end = state
            .indices
            .last()
            .ok_or("index")?
            .lines
            .utf16_for_byte(LineByte(range.end))?
            .0;
        assert_eq!(
            state.unscrolled_index(&edit, gpui::point(px(1e6), origin.y), &input.look, &text),
            Some(Utf16Offset(end))
        );
    }
    assert_eq!(
        state.unscrolled_index(&edit, gpui::point(px(-1e6), px(-1e6)), &input.look, &text),
        Some(Utf16Offset(0))
    );
    for (byte, _) in edit.text().char_indices() {
        if editing::grapheme_range(edit.text(), ByteOffset(byte))
            .start
            .0
            != byte
        {
            continue;
        }
        let units = state
            .indices
            .last()
            .ok_or("index")?
            .lines
            .utf16_for_byte(LineByte(byte))?
            .0;
        let rect = state
            .unscrolled_bounds(
                &edit,
                Utf16Offset(units)..Utf16Offset(units),
                &input.look,
                &text,
                false,
            )
            .into_iter()
            .next()
            .ok_or("boundary rect")?;
        assert_eq!(
            state.unscrolled_index(&edit, rect.origin, &input.look, &text),
            Some(Utf16Offset(units))
        );
    }
    let total = edit.text().encode_utf16().count();
    assert_eq!(
        state.unscrolled_index(&edit, gpui::point(px(1e6), px(1e6)), &input.look, &text),
        Some(Utf16Offset(total))
    );
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            state.unscrolled_index(&edit, gpui::point(px(value), px(20.)), &input.look, &text),
            None
        );
        assert_eq!(
            state.unscrolled_index(&edit, gpui::point(px(10.), px(value)), &input.look, &text),
            None
        );
    }
    let emoji = edit.text().find('🙂').ok_or("emoji")?;
    for range in [
        std::ops::Range {
            start: Utf16Offset(5),
            end: Utf16Offset(1),
        },
        Utf16Offset(usize::MAX)..Utf16Offset(usize::MAX),
        Utf16Offset(emoji + 1)..Utf16Offset(emoji + 1),
    ] {
        assert!(
            state
                .unscrolled_bounds(&edit, range, &input.look, &text, false)
                .is_empty()
        );
    }
    Ok(())
}

#[test]
fn multiline_ime_ten_thousand_paragraph_query_budget() -> TestResult {
    let (_app, text, mut input, edit) =
        setup(&"one two three four five six seven\n".repeat(10_000))?;
    let state = input.multiline.as_mut().ok_or("multiline")?;
    // Probe beyond the painted rows; the first query may materialize one chunk.
    for offset in [0, 33 * 5000, 33 * 9999] {
        state.unscrolled_bounds(
            &edit,
            Utf16Offset(offset)..Utf16Offset(offset),
            &input.look,
            &text,
            false,
        );
        let shapes = state.ime_shapes;
        let lines = &mut state.indices.last_mut().ok_or("index")?.lines;
        lines.take_work();
        lines.lookup_steps.set(0);
        assert_eq!(
            state
                .unscrolled_bounds(
                    &edit,
                    Utf16Offset(offset)..Utf16Offset(offset),
                    &input.look,
                    &text,
                    false
                )
                .len(),
            1
        );
        let lines = &mut state.indices.last_mut().ok_or("index")?.lines;
        let work = lines.take_work();
        assert!(
            lines.lookup_steps.get() <= 80,
            "{}",
            lines.lookup_steps.get()
        );
        assert_eq!(work.paragraphs_wrapped, 0);
        assert_eq!(work.bytes_copied, 0);
        assert_eq!(state.ime_shapes, shapes);
        eprintln!(
            "IME query offset={offset}: prefix comparisons={}, wraps={}, extra shapes={}",
            lines.lookup_steps.get(),
            work.paragraphs_wrapped,
            state.ime_shapes - shapes
        );
    }
    Ok(())
}
