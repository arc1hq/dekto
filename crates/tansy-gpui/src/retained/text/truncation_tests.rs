use super::*;
use tansy_core::EllipsizeMode;

#[test]
fn truncation_preserves_clusters_runs_and_maps_generated_bytes() {
    let source = "ae\u{301}👨‍👩‍👧🇯🇵\r\nxyz";
    let runs = [
        TextRun {
            len: 4,
            color: gpui::red(),
            ..TextRun::default()
        },
        TextRun {
            len: source.len() - 4,
            color: gpui::blue(),
            ..TextRun::default()
        },
    ];
    for mode in [
        EllipsizeMode::Tail,
        EllipsizeMode::Head,
        EllipsizeMode::Middle,
        EllipsizeMode::Clip,
    ] {
        for budget in 0..=source.chars().count() {
            let display = truncate_display(source, &runs, mode, |display| {
                display.content.chars().count() <= budget
            });
            assert!(display.content.chars().count() <= budget);
            assert_eq!(
                display.runs.iter().map(|run| run.len).sum::<usize>(),
                display.content.len()
            );
            for boundary in [display.prefix, display.suffix] {
                assert!(source.is_char_boundary(boundary));
                let cluster = editing::grapheme_range(source, ByteOffset(boundary));
                assert_eq!(cluster.start, cluster.end);
            }
            for (offset, _) in display.content.char_indices() {
                let source_offset = display.source_offset(DisplayOffset(offset));
                assert!(source.is_char_boundary(source_offset.0));
            }
            for run in &display.runs {
                assert!(run.color == gpui::red() || run.color == gpui::blue());
            }
            if display.affix > 0 {
                let cut = if display.prefix == 0 && display.suffix < source.len() {
                    display.suffix
                } else {
                    display.prefix
                };
                assert_eq!(
                    display.source_offset(DisplayOffset(display.prefix + 1)),
                    ByteOffset(cut)
                );
            }
        }
    }
}
