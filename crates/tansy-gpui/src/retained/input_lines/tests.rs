// Test offsets are locally bounded and failures should identify the violated assertion.
#![allow(clippy::indexing_slicing, clippy::unwrap_used)]
use super::*;
use gpui::{TestAppContext, font};
use proptest::prelude::*;

fn check(text: &str, index: &mut InputLines, wrapper: &mut LineWrapper) {
    let mut full = InputLines::new(text, index.width + px(1.), wrapper).unwrap();
    assert_eq!(index.totals, full.totals, "text={text:?}");
    let mut prefix = Totals::default();
    for chunk in &index.chunks {
        assert_eq!(chunk.prefix, prefix);
        assert!(chunk.paragraphs <= CHUNK_PARAGRAPHS);
        assert!(chunk.text.len() <= CHUNK_BYTES || chunk.paragraphs == 1);
        prefix = add(prefix, chunk.totals);
    }
    for pair in index.chunks.windows(2) {
        assert!(
            pair[0].text.len() + pair[1].text.len() > CHUNK_BYTES
                || pair[0].paragraphs + pair[1].paragraphs > CHUNK_PARAGRAPHS
        );
    }
    assert_eq!(prefix, index.totals);
    for row in 0..full.rows() {
        assert_eq!(
            index.row(RowIndex(row), wrapper),
            full.row(RowIndex(row), wrapper),
            "text={text:?}"
        );
    }
}

#[test]
fn random_edits_match_full_wrap() {
    let app = TestAppContext::single();
    let strategy = prop::collection::vec(
        (
            any::<usize>(),
            any::<usize>(),
            prop::sample::select(vec![
                "",
                "a",
                "\n",
                "  ",
                "hello world ",
                "🙂",
                "e\u{301}",
                "\n\n",
                "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            ]),
        ),
        1..80,
    );
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    runner
        .run(&strategy, |edits| {
            let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
            let mut text = "one two three\n\n    long initial paragraph words words".to_owned();
            let mut index = InputLines::new(&text, px(73.), &mut wrapper).unwrap();
            for (start, end, insertion) in edits {
                let boundaries: Vec<_> = text
                    .char_indices()
                    .map(|(byte, _)| byte)
                    .chain([text.len()])
                    .collect();
                let start = boundaries[start % boundaries.len()];
                let end = boundaries[end % boundaries.len()];
                let range = start.min(end)..start.max(end);
                text.replace_range(range.clone(), insertion);
                index
                    .edit(
                        &text,
                        ByteOffset(range.start)..ByteOffset(range.end),
                        insertion.len(),
                        &mut wrapper,
                    )
                    .unwrap();
                check(&text, &mut index, &mut wrapper);
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn lookups_and_affinity() {
    let app = TestAppContext::single();
    let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
    let text = "hello world and more🙂 words\n\nlast\n";
    let mut index = InputLines::new(text, px(55.), &mut wrapper).unwrap();
    for byte in text
        .char_indices()
        .map(|(byte, _)| byte)
        .chain([text.len()])
    {
        let units = index.utf16_for_byte(ByteOffset(byte)).unwrap();
        assert_eq!(index.byte_for_utf16(units), Ok(ByteOffset(byte)));
        let row = index
            .row_for_byte(ByteOffset(byte), Affinity::Downstream, &mut wrapper)
            .unwrap();
        let range = index.row(row, &mut wrapper).unwrap();
        assert!(range.start.0 <= byte && byte <= range.end.0);
    }
    for row in 0..index.rows() {
        let range = index.row(RowIndex(row), &mut wrapper).unwrap();
        assert_eq!(
            index.row_for_byte(range.start, Affinity::Downstream, &mut wrapper),
            Ok(RowIndex(row))
        );
        if row > 0 && index.row(RowIndex(row - 1), &mut wrapper).unwrap().end == range.start {
            assert_eq!(
                index.row_for_byte(range.start, Affinity::Upstream, &mut wrapper),
                Ok(RowIndex(row - 1))
            );
        }
    }
    let emoji = text.find('🙂').unwrap();
    let units = index.utf16_for_byte(ByteOffset(emoji)).unwrap();
    assert_eq!(
        index.byte_for_utf16(Utf16Offset(units.0 + 1)),
        Err(LineError::Offset)
    );
    assert_eq!(
        index.utf16_for_byte(ByteOffset(emoji + 1)),
        Err(LineError::Offset)
    );
    assert_eq!(
        index.row(RowIndex(index.rows()), &mut wrapper),
        Err(LineError::Offset)
    );
}

#[test]
fn hostile_counters_and_local_edit() {
    let app = TestAppContext::single();
    let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
    for text in ["a".repeat(1_048_576), "\n".repeat(1_048_576)] {
        let mut index = InputLines::new(&text, px(401.), &mut wrapper).unwrap();
        let work = index.take_work();
        assert!(work.chunks_built <= 4097);
        assert!(work.rows_wrapped <= 1_048_577);
        assert!(index.cache.len() <= 64);
        eprintln!(
            "hostile bytes={} chunks={} paragraphs={} rows={} copied={}",
            text.len(),
            work.chunks_built,
            work.paragraphs_wrapped,
            work.rows_wrapped,
            work.window_bytes
        );
    }
    let mut text = "hello world\n".repeat(10_000);
    let mut index = InputLines::new(&text, px(101.), &mut wrapper).unwrap();
    index.take_work();
    text.insert(60_005, 'a');
    index
        .edit(
            &text,
            ByteOffset(60_005)..ByteOffset(60_005),
            1,
            &mut wrapper,
        )
        .unwrap();
    let work = index.take_work();
    assert!(work.paragraphs_wrapped <= 2, "{work:?}");
    eprintln!("10k edit: {work:?}");
    check(&text, &mut index, &mut wrapper);
}

#[test]
fn restart_preserves_non_whitespace_context() {
    let app = TestAppContext::single();
    let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
    // Search also covers all-space and emergency grapheme wrapping, where a
    // restart must preserve GPUI's candidate state rather than merely indentation.
    let mut differs_without_context = false;
    for text in [
        "a          bb cc dd",
        "              ab cd ef gh",
        "aa bb cc dd ee ff",
        "🙂🙂 e\u{301}    xx yy",
    ] {
        let width = px(40.);
        let full: Vec<_> = wrapper
            .wrap_line(
                &[LineFragment::text(text)],
                width,
                IndentAdjustment::NoIndent,
            )
            .map(|boundary| boundary.ix)
            .collect();
        for (position, &start) in full.iter().enumerate() {
            let plain: Vec<_> = wrapper
                .wrap_line(
                    &[LineFragment::text(&text[start..])],
                    width,
                    IndentAdjustment::NoIndent,
                )
                .map(|boundary| start + boundary.ix)
                .collect();
            if plain != full[position + 1..] {
                eprintln!(
                    "restart difference text={text:?} start={start} full={:?} restarted={plain:?}",
                    &full[position + 1..]
                );
                differs_without_context = true;
            }
            let seeded = text[..start].chars().any(|character| character != ' ');
            let fragments = if seeded {
                vec![
                    LineFragment::element(px(0.), 0),
                    LineFragment::text(&text[start..]),
                ]
            } else {
                vec![LineFragment::text(&text[start..])]
            };
            let restarted: Vec<_> = wrapper
                .wrap_line(&fragments, width, IndentAdjustment::NoIndent)
                .map(|boundary| start + boundary.ix)
                .collect();
            assert_eq!(
                restarted,
                full[position + 1..],
                "text={text:?} start={start}"
            );
        }
    }
    assert!(differs_without_context);
}

#[test]
fn invalid_edits_are_atomic() {
    let app = TestAppContext::single();
    let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
    let mut index = InputLines::new("🙂x", px(50.), &mut wrapper).unwrap();
    let totals = index.totals;
    assert_eq!(
        index.edit("🙂x", ByteOffset(1)..ByteOffset(1), 0, &mut wrapper),
        Err(LineError::Offset)
    );
    assert_eq!(
        index.edit("x", ByteOffset(0)..ByteOffset(0), 0, &mut wrapper),
        Err(LineError::Damage)
    );
    assert_eq!(
        index.edit("", ByteOffset(6)..ByteOffset(6), 0, &mut wrapper),
        Err(LineError::Offset)
    );
    assert_eq!(index.totals, totals);
    assert!(matches!(
        InputLines::new("", px(f32::NAN), &mut wrapper),
        Err(LineError::Width)
    ));
}

#[test]
fn windows_chunks_and_cache_eviction() {
    let app = TestAppContext::single();
    let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
    let mut text = "a".repeat(200_000);
    let mut index = InputLines::new(&text, px(401.), &mut wrapper).unwrap();
    index.take_work();
    text.insert(100, 'b');
    index
        .edit(&text, ByteOffset(100)..ByteOffset(100), 1, &mut wrapper)
        .unwrap();
    let work = index.take_work();
    eprintln!("nonconverging windows: {work:?}");
    assert!(work.window_bytes >= 190_000 && work.window_bytes < 220_000);
    assert_eq!(work.paragraphs_wrapped, 1);
    check(&text, &mut index, &mut wrapper);
    let mut text = "🙂 row\n".repeat(20_000);
    let mut index = InputLines::new(&text, px(80.), &mut wrapper).unwrap();
    assert_eq!(index.cache.len(), 64);
    for row in [0, 1000, 5000, 19000, 20000] {
        let detail = index.row(RowIndex(row), &mut wrapper).unwrap();
        assert_eq!(
            index.row_for_byte(detail.start, Affinity::Downstream, &mut wrapper),
            Ok(RowIndex(row))
        );
    }
    let boundary = index.chunks[1].prefix.bytes;
    let range = boundary - 2..boundary + 5;
    text.replace_range(range.clone(), "joined\nnew\n");
    index
        .edit(
            &text,
            ByteOffset(range.start)..ByteOffset(range.end),
            11,
            &mut wrapper,
        )
        .unwrap();
    check(&text, &mut index, &mut wrapper);
    // The empty final paragraph can occupy a separate zero-byte chunk.
    let mut text = "\n".repeat(512);
    let mut index = InputLines::new(&text, px(80.), &mut wrapper).unwrap();
    text.replace_range(0..512, "\n");
    index
        .edit(&text, ByteOffset(0)..ByteOffset(512), 1, &mut wrapper)
        .unwrap();
    check(&text, &mut index, &mut wrapper);
}

#[test]
fn edits_preserve_restart_context_and_preceding_row() {
    let app = TestAppContext::single();
    let mut wrapper = app.text_system().line_wrapper(font(".ZedMono"), px(16.));
    for (original, range, insertion) in [
        ("a          bb cc dd", 11..11, "b"),
        ("a          bb cc dd", 0..1, " "),
        ("hello world ee\u{301}xx", 2..18, ""),
        ("aa bb cc dd ee ff", 4..9, ""),
    ] {
        let mut text = original.to_owned();
        let mut index = InputLines::new(&text, px(41.), &mut wrapper).unwrap();
        text.replace_range(range.clone(), insertion);
        index
            .edit(
                &text,
                ByteOffset(range.start)..ByteOffset(range.end),
                insertion.len(),
                &mut wrapper,
            )
            .unwrap();
        check(&text, &mut index, &mut wrapper);
    }
}
