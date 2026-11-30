//! `row_gap`, `column_gap` and `align_content` (v57) through the production surface
//! path: the specific gap winning over `gap` on its own axis in rows, columns and
//! single lines; every line distribution of a wrapping container with free cross
//! space, and none without it; the kinds that keep one line and so ignore line
//! packing; list rows spaced by the gap on the list's axis; table cells and modal
//! layers, which wrap; and a hover overlay setting any one of the three, laid out again
//! without a commit.
#![expect(
    clippy::float_cmp,
    reason = "every expected edge is a whole point at the headless scale, so equality is exact"
)]
use super::flex_wrap::{
    Placed, apply, attach, bounds, children, create, five, number, split, table,
};
use super::{fixtures::*, *};
use crate::headless::Headless;
use tansy_core::{
    AlignContent, Direction, Edges, Finite, FlexWrap, ItemExtent, Layer, ListAxis, ListConfig,
    ListExtent, ModalLayer, Overlay, Scroll,
};

/// The seven line distributions, in wire order.
const ALIGN_CONTENTS: [AlignContent; 7] = [
    AlignContent::Start,
    AlignContent::Center,
    AlignContent::End,
    AlignContent::Stretch,
    AlignContent::SpaceBetween,
    AlignContent::SpaceAround,
    AlignContent::SpaceEvenly,
];

fn gaps(gap: Option<f64>, row_gap: Option<f64>, column_gap: Option<f64>) -> Style {
    Style {
        gap: gap.map(number),
        row_gap: row_gap.map(number),
        column_gap: column_gap.map(number),
        ..Style::default()
    }
}

/// `x` and `y` of nodes 11 to 15.
fn origins(native: &mut Headless) -> Result<Vec<(f32, f32)>, Box<dyn Error>> {
    Ok(children(native)?
        .iter()
        .map(|&(x, y, _, _)| (x, y))
        .collect())
}

#[test]
fn a_specific_gap_wins_over_gap_on_its_own_axis_in_rows_columns_and_single_lines() -> TestResult {
    let row = |spacing: Style| Style {
        direction: Some(Direction::Row),
        flex_wrap: Some(FlexWrap::Wrap),
        width: Some(points(200.0)),
        ..spacing
    };
    let cases = [
        // Rows 16pt apart, items 20pt apart: two fit in 200pt (60 + 20 + 60).
        (
            row(gaps(Some(8.0), Some(16.0), Some(20.0))),
            [
                (0.0, 0.0),
                (80.0, 0.0),
                (0.0, 36.0),
                (80.0, 36.0),
                (0.0, 72.0),
            ],
        ),
        // Only the row gap: items keep `gap` between them, so three fit.
        (
            row(gaps(Some(8.0), Some(16.0), None)),
            [
                (0.0, 0.0),
                (68.0, 0.0),
                (136.0, 0.0),
                (0.0, 36.0),
                (68.0, 36.0),
            ],
        ),
        // Only the column gap: lines keep `gap` between them.
        (
            row(gaps(Some(8.0), None, Some(20.0))),
            [
                (0.0, 0.0),
                (80.0, 0.0),
                (0.0, 28.0),
                (80.0, 28.0),
                (0.0, 56.0),
            ],
        ),
        // A wrapping column: the row gap spaces items down a line (three fit in 70pt),
        // the column gap spaces the lines across.
        (
            Style {
                direction: Some(Direction::Column),
                flex_wrap: Some(FlexWrap::Wrap),
                ..Style {
                    width: Some(points(300.0)),
                    height: Some(points(70.0)),
                    ..gaps(Some(8.0), Some(4.0), Some(30.0))
                }
            },
            [
                (0.0, 0.0),
                (0.0, 24.0),
                (0.0, 48.0),
                (90.0, 0.0),
                (90.0, 24.0),
            ],
        ),
        // One row: the column gap is the main-axis gap and the row gap does nothing.
        (
            Style {
                direction: Some(Direction::Row),
                width: Some(points(400.0)),
                ..gaps(Some(8.0), Some(50.0), Some(20.0))
            },
            [
                (0.0, 0.0),
                (80.0, 0.0),
                (160.0, 0.0),
                (240.0, 0.0),
                (320.0, 0.0),
            ],
        ),
        // One column: the row gap is the main-axis gap and the column gap does nothing.
        (
            gaps(Some(8.0), Some(12.0), Some(50.0)),
            [
                (0.0, 0.0),
                (0.0, 32.0),
                (0.0, 64.0),
                (0.0, 96.0),
                (0.0, 128.0),
            ],
        ),
    ];
    for (parent, expected) in cases {
        let mut native = Headless::new()?;
        apply(&mut native, five(styled(parent.clone())))?;
        assert_eq!(origins(&mut native)?, expected, "{parent:?}");
    }
    Ok(())
}

/// A 200pt wrapping row, 8pt gaps, of five 60 by 20 children (two lines: three, then
/// two), sized by `size` and distributing its lines by `align_content`.
fn lines(size: &Style, align_content: Option<AlignContent>) -> Style {
    Style {
        direction: Some(Direction::Row),
        flex_wrap: Some(FlexWrap::Wrap),
        align_content,
        gap: Some(number(8.0)),
        width: Some(points(200.0)),
        ..size.clone()
    }
}

/// The tops of the two lines: those of nodes 11 and 14.
fn line_tops(native: &mut Headless) -> Result<[f32; 2], Box<dyn Error>> {
    Ok([bounds(native, 11)?.1, bounds(native, 14)?.1])
}

/// Line tops for each of `ALIGN_CONTENTS` when the lines (20 + 8 + 20 = 48pt) leave
/// 252pt free in a 300pt container: Taffy's `compute_alignment_offset` gives the first
/// line its share of the free space before it and every later line `gap` plus its
/// share between; `stretch` grows each line by 126pt instead.
const IN_300: [[f32; 2]; 7] = [
    [0.0, 28.0],
    [126.0, 154.0],
    [252.0, 280.0],
    [0.0, 154.0],
    [0.0, 280.0],
    [63.0, 217.0],
    [84.0, 196.0],
];

#[test]
fn align_content_distributes_the_free_cross_space_of_a_wrapping_container() -> TestResult {
    // Free cross space comes from a declared height, a minimum height, or a stretch by
    // the parent; without a declaration the lines pack at the start.
    let definite = Style {
        height: Some(points(300.0)),
        ..Style::default()
    };
    let minimum = Style {
        min_height: Some(points(300.0)),
        ..Style::default()
    };
    for align_content in std::iter::once(None).chain(ALIGN_CONTENTS.map(Some)) {
        let expected = match align_content {
            None => IN_300[0],
            Some(value) => {
                IN_300[ALIGN_CONTENTS
                    .iter()
                    .position(|&each| each == value)
                    .unwrap()]
            }
        };
        for size in [&definite, &minimum] {
            let mut native = Headless::new()?;
            apply(&mut native, five(styled(lines(size, align_content))))?;
            assert_eq!(
                line_tops(&mut native)?,
                expected,
                "{align_content:?} {size:?}"
            );
            assert_eq!(bounds(&mut native, 10)?.3, 300.0);
        }
        // A 300pt row stretches the wrapping row (node 10) to its height.
        let mut native = Headless::new()?;
        let mut ops = vec![
            create(
                9,
                styled(Style {
                    direction: Some(Direction::Row),
                    ..sized(400.0, 300.0)
                }),
            ),
            attach(0, 9),
            create(10, styled(lines(&Style::default(), align_content))),
            attach(9, 10),
        ];
        for child in 11..=15 {
            ops.extend([create(child, styled(sized(60.0, 20.0))), attach(10, child)]);
        }
        apply(&mut native, ops)?;
        assert_eq!(
            line_tops(&mut native)?,
            expected,
            "{align_content:?} stretched"
        );
    }
    Ok(())
}

#[test]
fn align_content_has_no_free_space_to_distribute_in_a_container_its_lines_size() -> TestResult {
    for align_content in std::iter::once(None).chain(ALIGN_CONTENTS.map(Some)) {
        let mut native = Headless::new()?;
        apply(
            &mut native,
            five(styled(lines(&Style::default(), align_content))),
        )?;
        assert_eq!(line_tops(&mut native)?, [0.0, 28.0], "{align_content:?}");
        assert_eq!(bounds(&mut native, 10)?.3, 48.0, "{align_content:?}");
    }
    Ok(())
}

#[test]
fn lines_that_overflow_their_container_fall_back_as_taffy_does() -> TestResult {
    // A 30pt container 50pt down holds 48pt of lines, 18pt too many. Taffy's
    // `apply_alignment_fallback`: stretch and space-between become a safe flex-start,
    // space-around and space-evenly a safe center, and a safe alignment that
    // overflows starts at the start; plain center and end overflow the start side.
    let size = Style {
        height: Some(points(30.0)),
        margin: Some(Edges {
            top: Finite::new(50.0)?,
            right: Finite::new(0.0)?,
            bottom: Finite::new(0.0)?,
            left: Finite::new(0.0)?,
        }),
        ..Style::default()
    };
    for (align_content, expected) in [
        (None, [50.0, 78.0]),
        (Some(AlignContent::Start), [50.0, 78.0]),
        (Some(AlignContent::Center), [41.0, 69.0]),
        (Some(AlignContent::End), [32.0, 60.0]),
        (Some(AlignContent::Stretch), [50.0, 78.0]),
        (Some(AlignContent::SpaceBetween), [50.0, 78.0]),
        (Some(AlignContent::SpaceAround), [50.0, 78.0]),
        (Some(AlignContent::SpaceEvenly), [50.0, 78.0]),
    ] {
        let mut native = Headless::new()?;
        apply(&mut native, five(styled(lines(&size, align_content))))?;
        assert_eq!(line_tops(&mut native)?, expected, "{align_content:?}");
    }
    Ok(())
}

#[test]
fn a_hover_overlay_that_sets_one_line_field_relayouts_without_a_commit() -> TestResult {
    let base = lines(
        &Style {
            height: Some(points(300.0)),
            ..Style::default()
        },
        None,
    );
    // Each overlay sets one field, so each is the only thing that can make the hover a
    // layout change. Observed: node 13's origin and the two line tops.
    for (overlay, hovered) in [
        // 300 - 20 - 8 - 20 = 252 free: 126 before the first line.
        (
            Style {
                align_content: Some(AlignContent::Center),
                ..Style::default()
            },
            ((136.0, 126.0), [126.0, 154.0]),
        ),
        (
            Style {
                row_gap: Some(number(30.0)),
                ..Style::default()
            },
            ((136.0, 0.0), [0.0, 50.0]),
        ),
        // 60 + 80 + 60 fills 200, so node 13 starts the second line.
        (
            Style {
                column_gap: Some(number(80.0)),
                ..Style::default()
            },
            ((0.0, 28.0), [0.0, 28.0]),
        ),
    ] {
        let mut native = Headless::new()?;
        let parent = Props {
            hover_style: Overlay::new(overlay.clone()),
            ..styled(base.clone())
        };
        apply(&mut native, five(parent))?;
        let observed = |native: &mut Headless| -> Result<_, Box<dyn Error>> {
            let (x, y, _, _) = bounds(native, 13)?;
            Ok(((x, y), line_tops(native)?))
        };
        let resting = ((136.0, 0.0), [0.0, 28.0]);
        assert_eq!(observed(&mut native)?, resting, "{overlay:?}");
        let frames = native.frames();
        native.move_pointer((10.0, 10.0));
        assert_eq!(native.frames(), frames + 1, "{overlay:?}");
        assert_eq!(observed(&mut native)?, hovered, "{overlay:?}");
        native.move_pointer((500.0, 400.0));
        assert_eq!(observed(&mut native)?, resting, "{overlay:?}");
    }
    Ok(())
}

#[test]
fn a_scroll_container_ignores_line_packing_as_it_ignores_wrap() -> TestResult {
    for align_content in std::iter::once(None).chain(ALIGN_CONTENTS.map(Some)) {
        let mut native = Headless::new()?;
        let viewport = Props {
            scroll: Scroll::Vertical,
            ..styled(Style {
                flex_wrap: Some(FlexWrap::Wrap),
                align_content,
                ..sized(300.0, 200.0)
            })
        };
        let content = styled(Style {
            height: Some(points(50.0)),
            ..Style::default()
        });
        apply(
            &mut native,
            vec![
                create(10, viewport),
                attach(0, 10),
                create(11, content),
                attach(10, 11),
            ],
        )?;
        assert_eq!(
            bounds(&mut native, 11)?,
            (0.0, 0.0, 300.0, 50.0),
            "{align_content:?}"
        );
    }
    Ok(())
}

#[test]
fn a_split_owns_its_gaps_and_its_single_line_whatever_it_declares() -> TestResult {
    let panes = |declared: Style| -> Result<Vec<Placed>, Box<dyn Error>> {
        let mut native = Headless::new()?;
        apply(&mut native, split(&declared)?)?;
        (11..=13).map(|pane| bounds(&mut native, pane)).collect()
    };
    let plain = panes(Style::default())?;
    assert_eq!(
        panes(Style {
            flex_wrap: Some(FlexWrap::Wrap),
            align_content: Some(AlignContent::End),
            ..gaps(Some(9.0), Some(20.0), Some(30.0))
        })?,
        plain
    );
    Ok(())
}

/// A 200 by 100 list of two rows 20pt long on `axis`, styled `style`: nodes 11 and 12.
fn spaced_list(axis: ListAxis, style: &Style) -> Result<Vec<Op>, Box<dyn Error>> {
    let list = Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis,
            extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
            overscan: None,
        })),
        style: Style {
            width: Some(points(200.0)),
            height: Some(points(100.0)),
            ..style.clone()
        }
        .into(),
        ..Props::default()
    };
    Ok(vec![
        create(10, list),
        attach(0, 10),
        create(11, Props::default()),
        attach(10, 11),
        create(12, Props::default()),
        attach(10, 12),
    ])
}

#[test]
fn a_list_spaces_its_rows_by_the_gap_on_its_axis() -> TestResult {
    // A vertical list stacks rows, so the row gap spaces them; a horizontal list sets
    // them side by side, so the column gap does. Each falls back to `gap`, and the
    // other axis's gap does nothing.
    for (gap, row_gap, column_gap, vertical, horizontal) in [
        (Some(4.0), None, None, 24.0, 24.0),
        (Some(4.0), Some(10.0), None, 30.0, 24.0),
        (Some(4.0), None, Some(10.0), 24.0, 30.0),
        (None, Some(10.0), Some(30.0), 30.0, 50.0),
        (Some(4.0), Some(0.0), Some(0.0), 20.0, 20.0),
    ] {
        let style = || Style {
            flex_wrap: Some(FlexWrap::Wrap),
            align_content: Some(AlignContent::End),
            ..gaps(gap, row_gap, column_gap)
        };
        let mut native = Headless::new()?;
        apply(&mut native, spaced_list(ListAxis::Vertical, &style())?)?;
        assert_eq!(
            [bounds(&mut native, 11)?, bounds(&mut native, 12)?],
            [(0.0, 0.0, 200.0, 20.0), (0.0, vertical, 200.0, 20.0)],
            "vertical {gap:?} {row_gap:?} {column_gap:?}"
        );
        let mut native = Headless::new()?;
        apply(&mut native, spaced_list(ListAxis::Horizontal, &style())?)?;
        assert_eq!(
            [bounds(&mut native, 11)?, bounds(&mut native, 12)?],
            [(0.0, 0.0, 20.0, 100.0), (horizontal, 0.0, 20.0, 100.0)],
            "horizontal {gap:?} {row_gap:?} {column_gap:?}"
        );
    }
    Ok(())
}

/// Native keeps wrapping on table cells and modal layers, whose own geometry it owns,
/// so their line packing applies to their children as on any View.
#[test]
fn a_table_cell_and_a_modal_layer_pack_their_wrapped_lines_as_they_declare() -> TestResult {
    for (align_content, cell_lines, layer_lines) in [
        (None, [0.0, 4.0], [0.0, 100.0, 200.0]),
        (
            Some(AlignContent::Center),
            [6.0, 10.0],
            [90.0, 190.0, 290.0],
        ),
        (Some(AlignContent::End), [12.0, 16.0], [180.0, 280.0, 380.0]),
    ] {
        // A cell filling a 20pt row of the 300pt table, whose one column takes the
        // whole width: three 120 by 4 children wrap onto two lines.
        let mut native = Headless::new()?;
        let mut ops = table(Style {
            direction: Some(Direction::Row),
            flex_wrap: Some(FlexWrap::Wrap),
            align_content,
            ..Style::default()
        })?;
        for child in 16..=18 {
            ops.extend([create(child, styled(sized(120.0, 4.0))), attach(15, child)]);
        }
        apply(&mut native, ops)?;
        let cell = bounds(&mut native, 15)?;
        // Two children fit on a line, three do not.
        assert!((240.0..360.0).contains(&cell.2), "{cell:?}");
        let tops = [bounds(&mut native, 16)?.1, bounds(&mut native, 18)?.1];
        assert_eq!(
            tops.map(|top| top - cell.1),
            cell_lines,
            "cell {align_content:?}"
        );
        // A modal layer fills the 640 by 480 window: three 400 by 100 children, one
        // per line.
        let mut native = Headless::new()?;
        let layer = Props {
            view: Layer::Modal(ModalLayer {
                open: true,
                ..ModalLayer::default()
            })
            .into(),
            style: Style {
                direction: Some(Direction::Row),
                flex_wrap: Some(FlexWrap::Wrap),
                align_content,
                ..Style::default()
            }
            .into(),
            ..Props::default()
        };
        let mut ops = vec![create(10, layer), attach(0, 10)];
        for child in 11..=13 {
            ops.extend([
                create(child, styled(sized(400.0, 100.0))),
                attach(10, child),
            ]);
        }
        apply(&mut native, ops)?;
        let tops: Vec<f32> = (11..=13)
            .map(|child| bounds(&mut native, child).map(|placed| placed.1))
            .collect::<Result<_, _>>()?;
        assert_eq!(tops, layer_lines, "layer {align_content:?}");
    }
    Ok(())
}
