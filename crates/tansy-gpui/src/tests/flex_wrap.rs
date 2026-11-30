//! `flex_wrap` and `align_self` (v55) through the production surface path: lines and
//! the gap between them, lines packed at the cross start, per-item cross alignment,
//! the kinds that keep one line whatever they declare, an overlay that wraps, and paint
//! culling of wrapped children.
#![expect(
    clippy::float_cmp,
    reason = "every expected edge is a whole point at the headless scale, so equality is exact"
)]
use super::support::TestWindow;
use super::{fixtures::*, *};
use crate::headless::{Headless, PaintedBounds};
use crate::shapes::{self, GRID_COLUMNS, GridLayout};
use tansy_core::{
    AlignSelf, Direction, FlexWrap, ItemExtent, ListAxis, ListConfig, ListExtent, Overlay, Scroll,
    Split, SplitPane, SplitThickness, Table, TableCell, ViewDeclarations,
};

/// Test node numbers are offsets into the JS identity range; 0 is the root.
const FIRST: u64 = 65_536;

pub(super) fn node(number: u64) -> NodeId {
    id(if number == 0 { 0 } else { FIRST + number })
}

pub(super) fn create(number: u64, props: Props) -> Op {
    view(FIRST + number, props)
}

pub(super) fn attach(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: node(parent),
        child: node(child),
    }
}

pub(super) fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    Ok(())
}

/// `x`, `y`, width and height in points.
pub(super) type Placed = (f32, f32, f32, f32);

pub(super) fn bounds(native: &mut Headless, number: u64) -> Result<Placed, Box<dyn Error>> {
    let PaintedBounds {
        x,
        y,
        width,
        height,
    } = native
        .painted_bounds(node(number))
        .ok_or_else(|| format!("node {number} was not painted"))?;
    Ok((x, y, width, height))
}

pub(super) fn number(value: f64) -> NonNegative {
    NonNegative::new(value).expect("test number")
}

/// A row 200pt wide whose children are 8pt apart on both axes.
fn row(wrap: Option<FlexWrap>) -> Style {
    Style {
        direction: Some(Direction::Row),
        flex_wrap: wrap,
        gap: Some(number(8.0)),
        width: Some(points(200.0)),
        ..Style::default()
    }
}

/// `parent` (node 10) holding five 60 by 20 children, nodes 11 to 15.
pub(super) fn five(parent: Props) -> Vec<Op> {
    let mut ops = vec![create(10, parent), attach(0, 10)];
    for child in 11..=15 {
        ops.extend([create(child, styled(sized(60.0, 20.0))), attach(10, child)]);
    }
    ops
}

/// Bounds of nodes 11 to 15.
pub(super) fn children(native: &mut Headless) -> Result<Vec<Placed>, Box<dyn Error>> {
    (11..=15).map(|child| bounds(native, child)).collect()
}

#[test]
fn a_wrapping_row_breaks_onto_lines_spaced_by_gap() -> TestResult {
    let mut native = Headless::new()?;
    apply(&mut native, five(styled(row(Some(FlexWrap::Wrap)))))?;
    // Three fit in 200pt (60 + 8 + 60 + 8 + 60 = 196); the gap also spaces the lines.
    assert_eq!(
        children(&mut native)?,
        [
            (0.0, 0.0, 60.0, 20.0),
            (68.0, 0.0, 60.0, 20.0),
            (136.0, 0.0, 60.0, 20.0),
            (0.0, 28.0, 60.0, 20.0),
            (68.0, 28.0, 60.0, 20.0),
        ]
    );
    assert_eq!(bounds(&mut native, 10)?, (0.0, 0.0, 200.0, 48.0));
    Ok(())
}

#[test]
fn a_wrapping_row_packs_its_lines_at_its_cross_start() -> TestResult {
    let mut native = Headless::new()?;
    let tall = Style {
        height: Some(points(300.0)),
        ..row(Some(FlexWrap::Wrap))
    };
    apply(&mut native, five(styled(tall)))?;
    // Stretched lines would share the 252pt left over and start the second at 154.
    let lines: Vec<f32> = children(&mut native)?.iter().map(|child| child.1).collect();
    assert_eq!(lines, [0.0, 0.0, 0.0, 28.0, 28.0]);
    Ok(())
}

#[test]
fn a_single_line_still_stretches_its_items_and_a_wrapping_one_sizes_them_to_its_line() -> TestResult
{
    for (wrap, height) in [
        (None, 100.0),
        (Some(FlexWrap::NoWrap), 100.0),
        // A wrapping row's one line is as tall as its tallest item, here none at all.
        (Some(FlexWrap::Wrap), 0.0),
    ] {
        let mut native = Headless::new()?;
        let parent = Style {
            min_height: Some(points(100.0)),
            ..row(wrap)
        };
        let child = Style {
            width: Some(points(30.0)),
            ..Style::default()
        };
        apply(
            &mut native,
            vec![
                create(10, styled(parent)),
                attach(0, 10),
                create(11, styled(child)),
                attach(10, 11),
            ],
        )?;
        assert_eq!(
            bounds(&mut native, 11)?,
            (0.0, 0.0, 30.0, height),
            "{wrap:?}"
        );
    }
    Ok(())
}

#[test]
fn align_self_overrides_the_parents_align_for_one_item() -> TestResult {
    let mut native = Headless::new()?;
    let parent = Style {
        direction: Some(Direction::Row),
        align: Some(tansy_core::Align::Start),
        ..sized(400.0, 100.0)
    };
    let item = |align_self, height: Option<f64>| {
        styled(Style {
            align_self,
            width: Some(points(20.0)),
            height: height.map(points),
            ..Style::default()
        })
    };
    let mut ops = vec![create(10, styled(parent)), attach(0, 10)];
    for (child, props) in [
        (11, item(None, Some(20.0))),
        (12, item(Some(AlignSelf::Auto), Some(20.0))),
        (13, item(Some(AlignSelf::Start), Some(20.0))),
        (14, item(Some(AlignSelf::Center), Some(20.0))),
        (15, item(Some(AlignSelf::End), Some(20.0))),
        (16, item(Some(AlignSelf::Stretch), None)),
    ] {
        ops.extend([create(child, props), attach(10, child)]);
    }
    apply(&mut native, ops)?;
    let placed: Vec<(f32, f32)> = (11..=16)
        .map(|child| bounds(&mut native, child).map(|(_, y, _, height)| (y, height)))
        .collect::<Result<_, _>>()?;
    assert_eq!(
        placed,
        [
            (0.0, 20.0),
            (0.0, 20.0),
            (0.0, 20.0),
            (40.0, 20.0),
            (80.0, 20.0),
            (0.0, 100.0),
        ]
    );
    Ok(())
}

#[test]
fn a_hover_overlay_that_wraps_reflows_in_the_frame_it_draws() -> TestResult {
    let mut native = Headless::new()?;
    let parent = Props {
        hover_style: Overlay::new(Style {
            flex_wrap: Some(FlexWrap::Wrap),
            ..Style::default()
        }),
        ..styled(row(None))
    };
    apply(&mut native, five(parent))?;
    // One line: the five shrink to share 200pt.
    assert!(
        children(&mut native)?
            .iter()
            .all(|child| child.1 == 0.0 && child.2 < 60.0)
    );
    let frames = native.frames();
    native.move_pointer((10.0, 10.0));
    assert_eq!(native.frames(), frames + 1);
    assert_eq!(bounds(&mut native, 14)?, (0.0, 28.0, 60.0, 20.0));
    native.move_pointer((500.0, 400.0));
    assert_eq!(bounds(&mut native, 14)?.1, 0.0);
    Ok(())
}

/// A 400pt-wide View holding a centred Text "aabbcc" (10pt glyphs of 6pt advance)
/// that declares `wrap`.
fn centred_text(wrap: Option<FlexWrap>) -> Vec<Op> {
    vec![
        view(65536, styled(sized(400.0, 100.0))),
        text(
            65537,
            styled(Style {
                flex_wrap: wrap,
                text_align: Some(tansy_core::TextAlign::Center),
                font_size: Some(number(10.0)),
                ..Style::default()
            }),
        ),
        raw(65538, "aabbcc"),
        append(65537, 65538),
        append(65536, 65537),
        append(0, 65536),
    ]
}

#[::core::prelude::v1::test]
fn a_paragraph_keeps_its_text_across_its_width_whatever_wrap_it_declares() -> TestResult {
    for wrap in [None, Some(FlexWrap::Wrap)] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::new(&mut app, centred_text(wrap))?;
        let lines = window
            .read(|surface| surface.renderer.painted_lines(id(65537)))
            .ok_or("paragraph lines")?;
        // Packed lines would shrink the text leaf to its 36pt and undo the centring.
        assert_eq!(f32::from(lines.bounds.size.width), 400.0, "{wrap:?}");
        assert_eq!(f32::from(lines.bounds.origin.x), 0.0, "{wrap:?}");
    }
    Ok(())
}

#[test]
fn a_scroll_container_keeps_its_content_on_one_line_stretched_across_it() -> TestResult {
    for wrap in [None, Some(FlexWrap::Wrap)] {
        let mut native = Headless::new()?;
        let viewport = Props {
            scroll: Scroll::Vertical,
            ..styled(Style {
                flex_wrap: wrap,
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
            "{wrap:?}"
        );
    }
    Ok(())
}

/// `align_self` on an absolute box placed by `top: 0` and `bottom: 0` with an auto height,
/// in a 200 by 100 parent of `direction`: `(y, height)` for no `align_self`, then for
/// start, center, end and stretch.
fn absolute_spans(direction: Direction) -> Result<Vec<(f32, f32)>, Box<dyn Error>> {
    let zero = tansy_core::SignedLength::Points(tansy_core::Finite::new(0.0)?);
    let auto = tansy_core::SignedLength::Auto;
    let mut spans = Vec::new();
    for align_self in [
        None,
        Some(AlignSelf::Start),
        Some(AlignSelf::Center),
        Some(AlignSelf::End),
        Some(AlignSelf::Stretch),
    ] {
        let mut native = Headless::new()?;
        let parent = Style {
            direction: Some(direction),
            ..sized(200.0, 100.0)
        };
        let child = Style {
            align_self,
            position: Some(tansy_core::Position::Absolute),
            inset: Some([zero, auto, zero, zero].into()),
            width: Some(points(20.0)),
            ..Style::default()
        };
        apply(
            &mut native,
            vec![
                create(10, styled(parent)),
                attach(0, 10),
                create(11, styled(child)),
                attach(10, 11),
            ],
        )?;
        let (_, y, _, height) = bounds(&mut native, 11)?;
        spans.push((y, height));
    }
    Ok(spans)
}

/// Taffy aligns an absolute box by `align_self` along the vertical axis whatever its
/// parent's direction, and a box aligned other than by stretch takes its content height
/// instead of the room between `top` and `bottom` (CSS's rule for absolute boxes).
#[test]
fn align_self_other_than_stretch_shrinks_an_absolute_box_between_opposing_insets() -> TestResult {
    for direction in [Direction::Row, Direction::Column] {
        assert_eq!(
            absolute_spans(direction)?,
            [
                (0.0, 100.0),
                (0.0, 0.0),
                (50.0, 0.0),
                (100.0, 0.0),
                (0.0, 100.0),
            ],
            "{direction:?}"
        );
    }
    Ok(())
}

/// A 300pt row split of three panes 150pt by default, with a 1pt divider, whose own
/// style adds `declared`.
pub(super) fn split(declared: &Style) -> Result<Vec<Op>, Box<dyn Error>> {
    let container = Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction: Direction::Row,
                thickness: SplitThickness::new(1.0)?,
                ..Split::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        style: Style {
            width: Some(points(300.0)),
            height: Some(points(100.0)),
            ..declared.clone()
        }
        .into(),
        ..Props::default()
    };
    let mut ops = vec![create(10, container), attach(0, 10)];
    for pane in 11..=13 {
        let props = Props {
            view: ViewDeclarations {
                split_pane: Some(SplitPane {
                    default_size: Some(number(150.0)),
                    ..SplitPane::default()
                }),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        };
        ops.extend([create(pane, props), attach(10, pane)]);
    }
    Ok(ops)
}

#[test]
fn a_split_keeps_its_panes_on_one_line_whatever_wrap_it_declares() -> TestResult {
    let mut panes = Vec::new();
    for wrap in [None, Some(FlexWrap::Wrap)] {
        let mut native = Headless::new()?;
        apply(
            &mut native,
            split(&Style {
                flex_wrap: wrap,
                ..Style::default()
            })?,
        )?;
        let placed = (11..=13)
            .map(|pane| bounds(&mut native, pane))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            placed.iter().all(|pane| pane.1 == 0.0),
            "{wrap:?} {placed:?}"
        );
        panes.push(placed);
    }
    assert_eq!(panes.first(), panes.get(1));
    Ok(())
}

fn fixed_list(style: &Style) -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: ListAxis::Vertical,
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
    })
}

/// A list View scrolls along its axis, so `Flow` keeps it on one line
/// (`retained::tests::a_list_view_keeps_one_line_as_the_scroll_container_it_is`), and its
/// rows are islands that are not its Taffy children anyway. An island row has no parent
/// to align against, so it ignores `align_self`. Both hold without any fl-1 code, so this
/// test guards the documented behaviour rather than a rule.
#[test]
fn a_list_ignores_wrap_and_its_rows_ignore_align_self() -> TestResult {
    for (wrap, align_self) in [
        (None, None),
        (Some(FlexWrap::Wrap), Some(AlignSelf::Center)),
        (Some(FlexWrap::Wrap), Some(AlignSelf::End)),
    ] {
        let mut native = Headless::new()?;
        let list = fixed_list(&Style {
            direction: Some(Direction::Row),
            flex_wrap: wrap,
            ..Style::default()
        })?;
        let row_style = Style {
            align_self,
            width: Some(points(60.0)),
            ..Style::default()
        };
        apply(
            &mut native,
            vec![
                create(10, list),
                attach(0, 10),
                create(11, styled(row_style.clone())),
                attach(10, 11),
                create(12, styled(row_style)),
                attach(10, 12),
            ],
        )?;
        assert_eq!(
            [bounds(&mut native, 11)?, bounds(&mut native, 12)?],
            [(0.0, 0.0, 200.0, 20.0), (0.0, 20.0, 200.0, 20.0)],
            "{wrap:?} {align_self:?}"
        );
    }
    Ok(())
}

/// A one-column table whose single body row holds one cell styled `cell`.
pub(super) fn table(cell: Style) -> Result<Vec<Op>, Box<dyn Error>> {
    let pane = Props {
        view: ViewDeclarations {
            split_pane: Some(SplitPane {
                default_size: Some(number(120.0)),
                ..SplitPane::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    let header = Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction: Direction::Row,
                thickness: SplitThickness::new(1.0)?,
                ..Split::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        style: Style {
            height: Some(points(28.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let table = Props {
        view: ViewDeclarations {
            table: Some(Table::default()),
            ..ViewDeclarations::default()
        }
        .into(),
        style: sized(300.0, 200.0).into(),
        ..Props::default()
    };
    let cell = Props {
        view: ViewDeclarations {
            table_cell: Some(TableCell::new(0)?),
            ..ViewDeclarations::default()
        }
        .into(),
        style: cell.into(),
        ..Props::default()
    };
    Ok(vec![
        create(10, table),
        attach(0, 10),
        create(11, header),
        attach(10, 11),
        create(12, pane),
        attach(11, 12),
        create(13, fixed_list(&Style::default())?),
        attach(10, 13),
        create(14, Props::default()),
        attach(13, 14),
        create(15, cell),
        attach(14, 15),
    ])
}

#[test]
fn a_table_cell_fills_its_row_whatever_align_self_it_declares() -> TestResult {
    let mut cells = Vec::new();
    for align_self in [
        None,
        Some(AlignSelf::Start),
        Some(AlignSelf::Center),
        Some(AlignSelf::End),
    ] {
        let mut native = Headless::new()?;
        apply(
            &mut native,
            table(Style {
                align_self,
                ..Style::default()
            })?,
        )?;
        let (_, row_y, _, row_height) = bounds(&mut native, 14)?;
        let cell = bounds(&mut native, 15)?;
        assert_eq!((cell.1, cell.3), (row_y, row_height), "{align_self:?}");
        cells.push(cell);
    }
    assert!(
        cells.iter().all(|cell| Some(cell) == cells.first()),
        "{cells:?}"
    );
    Ok(())
}

/// The tiles of `grid` painted in the latest frame, by index.
fn painted_tiles(window: &mut TestWindow, grid: &shapes::ScrollList) -> Vec<usize> {
    grid.rows
        .iter()
        .enumerate()
        .filter(|(_, tile)| window.painted(tile.get()).is_some())
        .map(|(index, _)| index)
        .collect()
}

/// Tiles of a `wrap_grid` whose 40pt line touches the window's 480pt height after the
/// content scrolled up by `offset`; the clip test is inclusive at both edges.
fn visible_tiles(tiles: usize, offset: f32) -> Vec<usize> {
    (0..tiles)
        .filter(|tile| {
            let top = f32::from(u16::try_from(tile / GRID_COLUMNS).unwrap()) * 44.0 - offset;
            top <= 480.0 && top + 40.0 >= 0.0
        })
        .collect()
}

#[::core::prelude::v1::test]
fn a_wrapped_grid_paints_exactly_its_visible_tiles_by_testing_each_one() -> TestResult {
    const TILES: usize = 400;
    let mut reads = Vec::new();
    for layout in [GridLayout::Wrap, GridLayout::Rows] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open_sized(&mut app, gpui::size(px(640.0), px(480.0)));
        let grid = shapes::wrap_grid(TILES, id(0), layout)?;
        for batch in grid.batches.clone() {
            window.commit(batch.ops)?;
        }
        assert_eq!(painted_tiles(&mut window, &grid), visible_tiles(TILES, 0.0));
        let before = window.counters().extent_reads;
        // The wheel event draws the frame it scrolled.
        let frames = window.frames();
        window.wheel((320.0, 240.0), -500.0);
        assert_eq!(window.frames(), frames + 1);
        let after = window.counters().extent_reads;
        assert_eq!(
            painted_tiles(&mut window, &grid),
            visible_tiles(TILES, 500.0),
            "{layout:?}"
        );
        reads.push(after - before);
    }
    let [wrap, rows] = reads[..] else {
        return Err("two layouts".into());
    };
    // A line restarts at the left, so the order check fails and every tile is tested:
    // linear in the tiles, not in the lines. Rows are searched, then their ten tiles.
    assert!(wrap >= TILES as u64, "{wrap}");
    assert!(rows < 200, "{rows}");
    Ok(())
}

#[test]
fn one_item_per_line_in_widening_order_keeps_the_search_and_paints_what_is_visible() -> TestResult {
    const ITEMS: u64 = 40;
    let mut native = Headless::new()?;
    let viewport = Props {
        scroll: Scroll::Vertical,
        ..styled(sized(100.0, 200.0))
    };
    let content = styled(Style {
        direction: Some(Direction::Row),
        flex_wrap: Some(FlexWrap::Wrap),
        shrink: Some(number(0.0)),
        ..Style::default()
    });
    let mut ops = vec![
        create(10, viewport),
        attach(0, 10),
        create(11, content),
        attach(10, 11),
    ];
    // Each item is wider than half the row, so each takes a line of its own; starts
    // stay at 0 and ends grow, so the main-axis order check passes.
    for item in 0..ITEMS {
        let width = 51.0 + f64::from(u32::try_from(item)?);
        ops.extend([
            create(100 + item, styled(sized(width, 20.0))),
            attach(11, 100 + item),
        ]);
    }
    apply(&mut native, ops)?;
    assert!(native.scroll_node(node(10), 0.0, -300.0));
    let painted: Vec<u64> = (0..ITEMS)
        .filter(|item| native.painted_bounds(node(100 + item)).is_some())
        .collect();
    // Lines 20pt apart; the inclusive clip 300..=500 touches items 14 (280..=300) to
    // 25 (500..=520).
    assert_eq!(painted, (14..=25).collect::<Vec<_>>());
    Ok(())
}
