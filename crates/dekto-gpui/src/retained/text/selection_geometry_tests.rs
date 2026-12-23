use super::debug_tests::selection_rects;
use super::*;
use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, WrapBoundary, point, size};

// Explicit advances make half-glyph and wrap-edge expectations independent of fonts.
fn line(source: &str, wraps: &[usize]) -> Arc<WrappedLineLayout> {
    let glyphs: Vec<_> = source
        .char_indices()
        .enumerate()
        .map(|(column, (index, _))| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "test strings have fewer than 100 glyphs"
            )]
            ShapedGlyph {
                id: GlyphId(0),
                index,
                position: point(px(column as f32 * 10.0), px(0.0)),
                is_emoji: false,
            }
        })
        .collect();
    #[expect(
        clippy::cast_precision_loss,
        reason = "test strings have fewer than 100 glyphs"
    )]
    let width = px(glyphs.len() as f32 * 10.0);
    Arc::new(WrappedLineLayout {
        unwrapped_layout: Arc::new(LineLayout {
            len: source.len(),
            width,
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            ..LineLayout::default()
        }),
        wrap_boundaries: wraps
            .iter()
            .map(|index| WrapBoundary {
                run_ix: 0,
                glyph_ix: *index,
            })
            .collect(),
        wrap_width: None,
    })
}

fn hit(source: &str, wraps: &[usize], align: TextAlign) -> TextHit {
    TextHit {
        lines: source
            .split('\n')
            .map(|source| line(source, wraps))
            .collect(),
        line_height: px(20.0),
        align,
        text: HitText::Source(source.to_owned().into()),
        line_tops: OnceCell::new(),
        targets: Rc::new(Targets {
            own: None,
            press: Spans {
                ranges: vec![],
                nodes: vec![],
            },
            hover: Spans {
                ranges: vec![],
                nodes: vec![],
            },
            rare: None,
        }),
    }
}

fn bounds() -> Bounds<Pixels> {
    Bounds::new(point(px(100.0), px(200.0)), size(px(100.0), px(100.0)))
}

fn query(hit: &TextHit, x: f32, y: f32) -> Option<usize> {
    hit.closest_boundary(bounds(), bounds().origin + point(px(x), px(y)))
}

#[test]
fn nearest_boundaries_cover_halves_alignment_wraps_and_hard_lf() {
    for (align, shift) in [
        (TextAlign::Left, 0.0),
        (TextAlign::Center, 30.0),
        (TextAlign::Right, 60.0),
    ] {
        let geometry = hit("abcd\nefgh", &[], align);
        assert!(geometry.line_tops.get().is_none());
        for column in 0_u8..4 {
            assert_eq!(
                query(&geometry, shift + f32::from(column) * 10.0 + 4.0, 5.0),
                Some(usize::from(column))
            );
            assert_eq!(
                query(&geometry, shift + f32::from(column) * 10.0 + 6.0, 5.0),
                Some(usize::from(column) + 1)
            );
        }
        assert_eq!(query(&geometry, -50.0, 5.0), Some(0));
        assert_eq!(query(&geometry, 200.0, 5.0), Some(4));
        assert_eq!(query(&geometry, -50.0, 20.0), Some(5));
        assert_eq!(query(&geometry, 50.0, -1.0), Some(0));
        assert_eq!(query(&geometry, 0.0, 40.0), Some(9));
        assert!(geometry.line_tops.get().is_some());
        let wrapped = hit("abcdefgh", &[4], align);
        assert_eq!(query(&wrapped, shift + 4.0, 21.0), Some(4));
        assert_eq!(query(&wrapped, shift + 6.0, 21.0), Some(5));
        assert_eq!(query(&wrapped, 200.0, 1.0), Some(4));
        assert_eq!(query(&wrapped, -20.0, 21.0), Some(4));
    }
}

#[test]
fn hits_snap_combining_and_emoji_clusters_and_reject_nonfinite_points() {
    let geometry = hit("e\u{301}👩‍💻中", &[], TextAlign::Left);
    for column in 0_u8..60 {
        let offset = query(&geometry, f32::from(column), 1.0).unwrap();
        let cluster = editing::grapheme_range(geometry.text.laid_out(), ByteOffset(offset));
        assert_eq!(cluster.start, cluster.end);
    }
    assert_eq!(query(&geometry, f32::NAN, 0.0), None);
    assert_eq!(query(&geometry, 0.0, f32::INFINITY), None);
    assert_eq!(query(&hit("", &[], TextAlign::Center), 20.0, 1.0), Some(0));
}

#[test]
fn crlf_row_ends_and_glyphs_under_the_pointer_are_content_boundaries() {
    let geometry = hit("a\r\nb", &[], TextAlign::Left);
    for x in [-5.0, 4.0, 6.0, 14.0, 16.0, 200.0] {
        let offset = query(&geometry, x, 1.0).unwrap();
        let cluster = editing::grapheme_range(geometry.text.laid_out(), ByteOffset(offset));
        assert_eq!(cluster.start, cluster.end, "x {x} gave {offset}");
    }
    assert_eq!(query(&geometry, 200.0, 1.0), Some(1));
    assert_eq!(query(&geometry, 200.0, 21.0), Some(4));
    let words = hit("abcd ef", &[], TextAlign::Left);
    let under = |x: f32| {
        let position = bounds().origin + point(px(x), px(1.0));
        let found = words.pointer_boundaries(bounds(), position).unwrap();
        (found.nearest, found.under)
    };
    assert_eq!(under(34.0), (3, 3));
    assert_eq!(under(36.0), (4, 3));
    assert_eq!(under(-10.0), (0, 0));
    assert_eq!(under(200.0), (7, 7));
}

/// At every scale and line height, fragments of a full selection tile the rows
/// without overlap, a row's bottom is the next row's top, and a selection hit at a
/// fragment's exact top resolves to that fragment's row.
#[test]
fn fractional_rows_tile_and_hits_agree_at_every_scale_and_width() {
    let origin = Bounds::new(point(px(0.0), px(0.0)), size(px(100.0), px(1.0e4)));
    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        for logical in [16.8_f32, 19.2, 13.3, 21.7] {
            let metrics = Metrics {
                font_size: px(16.0),
                line_height: px(logical),
            };
            let line_height = metrics.snapped_line_height(scale);
            for wraps in [0_usize, 1, 3, 5, 9] {
                let wrap_at: Vec<usize> = (1..=wraps).collect();
                let source = "abcdefghij\nabcdefghij\nab";
                let mut geometry = hit(source, &[], TextAlign::Left);
                geometry.line_height = line_height;
                geometry.lines = vec![
                    line("abcdefghij", &wrap_at),
                    line("abcdefghij", &wrap_at),
                    line("ab", &[]),
                ];
                let starts: Vec<usize> = [0, 11]
                    .into_iter()
                    .flat_map(|line_start| {
                        std::iter::once(0)
                            .chain(1..=wraps)
                            .map(move |row| line_start + row)
                    })
                    .chain([22])
                    .collect();
                for width in [1.0_f32, 37.5, 100.0] {
                    let rects = selection_rects(
                        &geometry.lines,
                        line_height,
                        TextAlign::Left,
                        px(width),
                        0..source.len(),
                    );
                    let case =
                        format!("scale {scale} height {logical} wraps {wraps} width {width}");
                    assert_eq!(rects.len(), starts.len(), "{case}");
                    assert!(
                        rects.windows(2).all(
                            |pair| matches!(pair, [above, below] if above.bottom() <= below.top())
                        ),
                        "{case}: {rects:?}"
                    );
                    for (rect, start) in rects.iter().zip(&starts) {
                        let position = point(px(-50.0), rect.top());
                        assert_eq!(
                            geometry.closest_boundary(origin, position),
                            Some(*start),
                            "{case}: row at {rect:?}"
                        );
                    }
                    let last = rects.last().unwrap();
                    let below = point(px(-50.0), last.top() + line_height);
                    assert_eq!(geometry.closest_boundary(origin, below), Some(source.len()));
                }
            }
        }
    }
}

#[test]
fn fractional_rows_are_disjoint_at_a_hard_line() {
    let lines = vec![line("abcdef", &[1, 2, 3, 4, 5]), line("g", &[])];
    let rectangles = selection_rects(&lines, px(16.8), TextAlign::Left, px(100.0), 0..8);
    assert_eq!(rectangles.len(), 7);
    assert!(
        rectangles
            .windows(2)
            .all(|pair| matches!(pair, [above, below] if above.bottom() <= below.top())),
        "{rectangles:?}"
    );
}

fn rect(left: f32, top: f32, width: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(left), px(top)), size(px(width), px(20.0)))
}

#[test]
fn rectangles_cover_rows_wraps_hard_lf_and_empty_ranges() {
    let single = vec![line("abcd", &[])];
    assert_eq!(
        selection_rects(&single, px(20.0), TextAlign::Left, px(100.0), 1..3),
        vec![rect(10.0, 0.0, 20.0)]
    );
    assert!(selection_rects(&single, px(20.0), TextAlign::Left, px(100.0), 2..2).is_empty());
    let wrapped = vec![line("abcdefgh", &[4])];
    assert_eq!(
        selection_rects(&wrapped, px(20.0), TextAlign::Left, px(100.0), 2..6),
        vec![rect(20.0, 0.0, 80.0), rect(0.0, 20.0, 20.0)]
    );
    assert_eq!(
        selection_rects(&wrapped, px(20.0), TextAlign::Center, px(100.0), 2..6),
        vec![rect(50.0, 0.0, 50.0), rect(30.0, 20.0, 20.0)]
    );
    let hard = vec![line("abcd", &[]), line("efgh", &[])];
    assert_eq!(
        selection_rects(&hard, px(20.0), TextAlign::Right, px(100.0), 2..7),
        vec![rect(80.0, 0.0, 20.0), rect(60.0, 20.0, 20.0)]
    );
    assert_eq!(
        selection_rects(&hard, px(20.0), TextAlign::Left, px(100.0), 4..5),
        vec![rect(40.0, 0.0, 60.0)]
    );
    let empty = vec![line("", &[]), line("", &[])];
    assert_eq!(
        selection_rects(&empty, px(20.0), TextAlign::Left, px(100.0), 0..1),
        vec![rect(0.0, 0.0, 100.0)]
    );
}

/// A band reaches the right edge only where the selection runs past its row's end, as
/// `NSTextView` draws it (txt-3): a row selected to its end gets one over its text, the last
/// row, a row up to its wrap, and nothing for a selection that ends where a line starts.
#[test]
fn a_band_reaches_the_edge_only_past_its_rows_end() {
    let single = vec![line("abcd", &[])];
    assert_eq!(
        selection_rects(&single, px(20.0), TextAlign::Left, px(100.0), 0..4),
        vec![rect(0.0, 0.0, 40.0)]
    );
    let wrapped = vec![line("abcdefgh", &[4])];
    assert_eq!(
        selection_rects(&wrapped, px(20.0), TextAlign::Left, px(100.0), 0..4),
        vec![rect(0.0, 0.0, 40.0)]
    );
    let hard = vec![line("abcd", &[]), line("efgh", &[])];
    assert_eq!(
        selection_rects(&hard, px(20.0), TextAlign::Left, px(100.0), 0..5),
        vec![rect(0.0, 0.0, 100.0)]
    );
}

#[test]
fn binary_lookup_equals_linear_walk_on_generated_paragraphs() {
    let strategy = proptest::collection::vec(0_usize..18, 1..40);
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    runner
        .run(&strategy, |lengths| {
            let mut source = String::new();
            let mut lines = Vec::new();
            for (index, length) in lengths.into_iter().enumerate() {
                let text = "a".repeat(length);
                if index > 0 {
                    source.push('\n');
                }
                source.push_str(&text);
                lines.push(line(&text, if length > 7 { &[4, 7] } else { &[] }));
            }
            let mut geometry = hit(&source, &[], TextAlign::Center);
            geometry.lines = lines;
            for step in -1_i16..150 {
                let y = f32::from(step) * 9.5;
                let x = f32::from(step.rem_euclid(14)) * 11.0 - 20.0;
                let mut top = 0.0;
                let mut start = 0;
                let mut expected = Some(if y < 0.0 { 0 } else { source.len() });
                if y >= 0.0 {
                    for line in &geometry.lines {
                        let height = f32::from(line.size(px(20.0)).height);
                        if y < top + height {
                            let local_text = &source[start..start + line.len()];
                            let mut local = hit(local_text, &[], geometry.align);
                            local.lines = vec![Arc::clone(line)];
                            expected = query(&local, x, y - top).map(|offset| start + offset);
                            break;
                        }
                        top += height;
                        start += line.len() + 1;
                    }
                }
                proptest::prop_assert_eq!(query(&geometry, x, y), expected);
            }
            Ok(())
        })
        .unwrap();
}
