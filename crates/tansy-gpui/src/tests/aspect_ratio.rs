//! `aspect_ratio` (v56) through the production surface path: an axis derived from a
//! stretched, declared or percentage one, the growth bound that keeps nested ratios
//! finite, an overlay that sets one, and the native boxes that ignore it.
#![expect(
    clippy::float_cmp,
    reason = "every expected edge is a whole or binary-fraction point at the headless scale, so equality is exact"
)]
use super::{fixtures::*, *};
use crate::headless::{Headless, PaintedBounds};
use tansy_core::{
    AspectRatio, Direction, Edges, EstimatedItemExtent, Finite, ItemExtent, Layer, ListAxis,
    ListConfig, ListExtent, MAX_ASPECT_RATIO, MIN_ASPECT_RATIO, ModalLayer, Overlay, PropsPatch,
    Split, SplitPane, SplitThickness, Table, TableCell, ViewDeclarations,
};

/// Test node numbers are offsets into the JS identity range; 0 is the root.
const FIRST: u64 = 65_536;

fn node(number: u64) -> NodeId {
    id(if number == 0 { 0 } else { FIRST + number })
}

fn create(number: u64, props: Props) -> Op {
    view(FIRST + number, props)
}

fn attach(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: node(parent),
        child: node(child),
    }
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    Ok(())
}

/// `x`, `y`, width and height in points.
type Placed = (f32, f32, f32, f32);

fn bounds(native: &mut Headless, number: u64) -> Result<Placed, Box<dyn Error>> {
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

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).expect("test number")
}

fn ratio(value: f64) -> AspectRatio {
    AspectRatio::new(value).expect("test ratio")
}

fn percent(value: f64) -> Length {
    Length::Percent(number(value))
}

#[test]
fn a_ratio_derives_the_auto_axis_from_the_other() -> TestResult {
    let mut native = Headless::new()?;
    let column = Style {
        align: Some(tansy_core::Align::Start),
        ..sized(320.0, 400.0)
    };
    apply(
        &mut native,
        vec![
            create(10, styled(column)),
            attach(0, 10),
            // A percentage width derives the height: 160 / (16 / 9) = 90.
            create(
                11,
                styled(Style {
                    width: Some(percent(50.0)),
                    aspect_ratio: Some(ratio(16.0 / 9.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 11),
            // A declared height derives the width.
            create(
                12,
                styled(Style {
                    height: Some(points(30.0)),
                    aspect_ratio: Some(ratio(2.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 12),
            // The border box keeps the ratio, padding included.
            create(
                13,
                styled(Style {
                    width: Some(points(100.0)),
                    padding: Some([number(10.0); 4].into()),
                    aspect_ratio: Some(ratio(4.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 13),
            // A row stretches its child's height, and the ratio derives its width.
            create(
                14,
                styled(Style {
                    direction: Some(Direction::Row),
                    height: Some(points(40.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 14),
            create(
                15,
                styled(Style {
                    aspect_ratio: Some(ratio(0.5)),
                    ..Style::default()
                }),
            ),
            attach(14, 15),
            create(
                16,
                styled(Style {
                    width: Some(points(100.0)),
                    max_height: Some(points(30.0)),
                    aspect_ratio: Some(ratio(1.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 16),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 160.0, 90.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 90.0, 60.0, 30.0));
    assert_eq!(bounds(&mut native, 13)?, (0.0, 120.0, 100.0, 25.0));
    assert_eq!(bounds(&mut native, 15)?, (0.0, 145.0, 20.0, 40.0));
    // A max height is carried through the ratio to the width (Taffy, after CSS Working
    // Group issue 10997), so a declared 100pt width lays out 30pt wide.
    assert_eq!(bounds(&mut native, 16)?, (0.0, 185.0, 30.0, 30.0));
    Ok(())
}

#[test]
fn a_text_input_and_a_text_box_derive_their_height_from_their_width() -> TestResult {
    let mut native = Headless::new()?;
    let input = Op::Create {
        id: node(11),
        kind: Kind::TextInput(Box::new(tansy_core::TextInputProps {
            props: styled(Style {
                width: Some(points(100.0)),
                aspect_ratio: Some(ratio(2.0)),
                ..Style::default()
            }),
            ..tansy_core::TextInputProps::default()
        })),
    };
    apply(
        &mut native,
        vec![
            create(
                10,
                styled(Style {
                    align: Some(tansy_core::Align::Start),
                    ..sized(300.0, 400.0)
                }),
            ),
            attach(0, 10),
            input,
            attach(10, 11),
            text(
                FIRST + 12,
                styled(Style {
                    width: Some(points(120.0)),
                    aspect_ratio: Some(ratio(4.0)),
                    ..Style::default()
                }),
            ),
            raw(FIRST + 13, "Ratio"),
            attach(12, 13),
            attach(10, 12),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 100.0, 50.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 50.0, 120.0, 30.0));
    Ok(())
}

#[test]
fn a_stretched_width_derives_the_height_and_declared_sizes_win() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            create(10, styled(sized(300.0, 600.0))),
            attach(0, 10),
            create(
                11,
                styled(Style {
                    aspect_ratio: Some(ratio(3.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 11),
            // Both sizes declared: the ratio has nothing to derive.
            create(
                12,
                styled(Style {
                    aspect_ratio: Some(ratio(3.0)),
                    ..sized(50.0, 50.0)
                }),
            ),
            attach(10, 12),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 300.0, 100.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 100.0, 50.0, 50.0));
    Ok(())
}

#[test]
fn a_pressed_overlay_that_sets_a_ratio_relayouts_without_a_commit() -> TestResult {
    let mut native = Headless::new()?;
    let props = Props {
        press: true,
        pressed_style: Overlay::new(Style {
            aspect_ratio: Some(ratio(2.0)),
            ..Style::default()
        }),
        ..styled(Style {
            width: Some(points(100.0)),
            height: Some(Length::Auto),
            min_height: Some(points(10.0)),
            ..Style::default()
        })
    };
    apply(
        &mut native,
        vec![
            create(
                10,
                styled(Style {
                    align: Some(tansy_core::Align::Start),
                    ..sized(300.0, 300.0)
                }),
            ),
            attach(0, 10),
            create(11, props),
            attach(10, 11),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 100.0, 10.0));
    native.press_down((5.0, 5.0));
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 100.0, 50.0));
    native.release((5.0, 5.0));
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 100.0, 10.0));
    Ok(())
}

#[test]
fn the_growth_bound_counts_a_ratio_and_drops_one_past_it() {
    let bounded = |aspect_ratio: f64, growth: f64| {
        let style = Style {
            aspect_ratio: Some(ratio(aspect_ratio)),
            ..Style::default()
        };
        let (style, next) = crate::style::bounded_percentages(&style, growth);
        (style.aspect_ratio.map(AspectRatio::get), next)
    };
    // A ratio or its reciprocal, whichever is larger, multiplies the growth.
    assert_eq!(bounded(4.0, 2.0), (Some(4.0), 8.0));
    assert_eq!(bounded(0.25, 2.0), (Some(0.25), 8.0));
    assert_eq!(bounded(1.0, 2.0), (Some(1.0), 2.0));
    // At the bound a ratio stays; past it the ratio goes and the growth is unchanged.
    assert_eq!(
        bounded(MAX_ASPECT_RATIO, 1.0),
        (Some(MAX_ASPECT_RATIO), tansy_core::MAX_MAGNITUDE)
    );
    assert_eq!(
        bounded(MIN_ASPECT_RATIO, 1.0),
        (Some(MIN_ASPECT_RATIO), tansy_core::MAX_MAGNITUDE)
    );
    assert_eq!(bounded(MAX_ASPECT_RATIO, 2.0), (None, 2.0));
    assert_eq!(bounded(MIN_ASPECT_RATIO, 2.0), (None, 2.0));
    assert_eq!(
        bounded(2.0, tansy_core::MAX_MAGNITUDE),
        (None, tansy_core::MAX_MAGNITUDE)
    );
}

/// Lays out `ops` on a thread with the depth limit's stack and returns the bounds of
/// the chain's first node (FIRST, the root's child) and of its deepest.
fn deep(ops: Vec<Vec<Op>>) -> Result<(Placed, Placed), String> {
    let placed = |native: &mut Headless, wire: u64| {
        native
            .painted_bounds(id(wire))
            .map(|bounds| (bounds.x, bounds.y, bounds.width, bounds.height))
            .ok_or_else(|| format!("node {wire} was not painted"))
    };
    std::thread::Builder::new()
        .stack_size(REQUIRED_STACK_BYTES)
        .spawn(move || {
            let mut native = Headless::new().map_err(|error| error.to_string())?;
            for batch_ops in ops {
                apply(&mut native, batch_ops).map_err(|error| error.to_string())?;
            }
            let first = placed(&mut native, FIRST)?;
            let last = placed(&mut native, FIRST + tansy_core::MAX_DEPTH as u64 - 1)?;
            Ok((first, last))
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "layout panicked".to_owned())?
}

fn finite((x, y, width, height): Placed) -> bool {
    [x, y, width, height].iter().all(|side| side.is_finite())
}

#[::core::prelude::v1::test]
fn nested_extreme_ratios_at_the_depth_limit_stay_finite() -> TestResult {
    let (first, last) = deep(ratio_chain(false))?;
    // The first level is at the bound, so its ratio applies: 640pt wide, 2^24 times
    // as tall. Every deeper ratio is past the bound and dropped.
    assert_eq!(first, (0.0, 0.0, 640.0, 640.0 * 16_777_216.0));
    assert!(finite(last), "{last:?}");
    Ok(())
}

#[::core::prelude::v1::test]
fn nested_extreme_ratios_and_percentages_at_the_depth_limit_stay_finite() -> TestResult {
    let (first, last) = deep(ratio_chain(true))?;
    assert!(finite(first) && first.3 > first.2, "{first:?}");
    assert!(finite(last), "{last:?}");
    Ok(())
}

fn ratio_style(aspect_ratio: f64) -> Style {
    Style {
        aspect_ratio: Some(ratio(aspect_ratio)),
        ..Style::default()
    }
}

#[test]
fn a_modal_layer_fills_the_window_whatever_ratio_it_declares() -> TestResult {
    let mut native = Headless::new()?;
    let props = Props {
        view: Layer::Modal(ModalLayer {
            open: true,
            ..ModalLayer::default()
        })
        .into(),
        style: ratio_style(4.0).into(),
        ..Props::default()
    };
    apply(&mut native, vec![create(10, props), attach(0, 10)])?;
    assert_eq!(bounds(&mut native, 10)?, (0.0, 0.0, 640.0, 480.0));
    Ok(())
}

/// A one-column table whose single body row holds one cell styled `cell`.
fn table(cell: Style) -> Result<Vec<Op>, Box<dyn Error>> {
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
        create(13, list(ListExtent::Fixed(ItemExtent::new(20.0)?))),
        attach(10, 13),
        create(14, Props::default()),
        attach(13, 14),
        create(15, cell),
        attach(14, 15),
    ])
}

#[test]
fn a_table_cell_fills_its_row_whatever_ratio_it_declares() -> TestResult {
    let mut cells = Vec::new();
    for style in [Style::default(), ratio_style(1.0), ratio_style(10.0)] {
        let mut native = Headless::new()?;
        apply(&mut native, table(style.clone())?)?;
        let (_, row_y, _, row_height) = bounds(&mut native, 14)?;
        let cell = bounds(&mut native, 15)?;
        assert_eq!((cell.1, cell.3), (row_y, row_height), "{style:?}");
        cells.push(cell);
    }
    assert!(
        cells.iter().all(|cell| Some(cell) == cells.first()),
        "{cells:?}"
    );
    Ok(())
}

/// A 300 by 100pt row split that aligns its panes at the top, with two panes 150pt by
/// default and at least 120pt wide, each holding a 10pt square, and a 1pt divider; the
/// first pane takes `pane`.
fn split(pane: Style) -> Result<Vec<Op>, Box<dyn Error>> {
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
            align: Some(tansy_core::Align::Start),
            ..sized(300.0, 100.0)
        }
        .into(),
        ..Props::default()
    };
    let mut ops = vec![create(10, container), attach(0, 10)];
    for (number, style) in [(11, pane), (12, Style::default())] {
        let props = Props {
            view: ViewDeclarations {
                split_pane: Some(SplitPane {
                    min: self::number(120.0),
                    default_size: Some(self::number(150.0)),
                    ..SplitPane::default()
                }),
                ..ViewDeclarations::default()
            }
            .into(),
            style: style.into(),
            ..Props::default()
        };
        ops.extend([create(number, props), attach(10, number)]);
    }
    // Identities only grow within a batch, so the squares come after both panes.
    for pane in [11, 12] {
        ops.extend([
            create(pane + 10, styled(sized(10.0, 10.0))),
            attach(pane, pane + 10),
        ]);
    }
    Ok(ops)
}

#[test]
fn a_split_pane_keeps_its_native_size_whatever_ratio_it_declares() -> TestResult {
    let mut panes = Vec::new();
    for style in [Style::default(), ratio_style(4.0), ratio_style(0.25)] {
        let mut native = Headless::new()?;
        apply(&mut native, split(style.clone())?)?;
        let placed = [bounds(&mut native, 11)?, bounds(&mut native, 12)?];
        // A kept ratio would carry the native 120pt minimum width to a 30pt (or
        // 480pt) minimum height: Taffy transfers min and max sizes through a ratio.
        assert!(
            placed.iter().all(|pane| pane.3 == 10.0),
            "{style:?} {placed:?}"
        );
        panes.push(placed);
    }
    assert!(
        panes.iter().all(|placed| Some(placed) == panes.first()),
        "{panes:?}"
    );
    // Control: outside a split the same minimum width is carried to the height.
    let mut native = Headless::new()?;
    let row = Style {
        direction: Some(Direction::Row),
        align: Some(tansy_core::Align::Start),
        ..sized(300.0, 100.0)
    };
    let pane = Style {
        basis: Some(points(150.0)),
        min_width: Some(points(120.0)),
        ..ratio_style(4.0)
    };
    apply(
        &mut native,
        vec![
            create(10, styled(row)),
            attach(0, 10),
            create(11, styled(pane)),
            attach(10, 11),
            create(21, styled(sized(10.0, 10.0))),
            attach(11, 21),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 150.0, 30.0));
    Ok(())
}

/// A vertical, unwindowed list 200 by 100pt whose rows take `extent`.
fn list(extent: ListExtent) -> Props {
    Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: ListAxis::Vertical,
            extent,
            overscan: None,
        })),
        style: sized(200.0, 100.0).into(),
        ..Props::default()
    }
}

/// Bounds of the two rows (nodes 11 and 12) of a list taking `extent`, whose first row
/// declares `aspect_ratio` and whose second is 10pt tall; `None` for a row not painted.
fn rows(extent: ListExtent, aspect_ratio: f64) -> Result<[Option<Placed>; 2], Box<dyn Error>> {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            create(10, list(extent)),
            attach(0, 10),
            create(11, styled(ratio_style(aspect_ratio))),
            attach(10, 11),
            create(
                12,
                styled(Style {
                    height: Some(points(10.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 12),
        ],
    )?;
    Ok([bounds(&mut native, 11).ok(), bounds(&mut native, 12).ok()])
}

#[test]
fn fixed_list_rows_ignore_a_ratio_and_measured_rows_derive_their_extent_from_it() -> TestResult {
    // Fixed rows: the declared extent is both the row's height and its slot.
    assert_eq!(
        rows(ListExtent::Fixed(ItemExtent::new(20.0)?), 2.0)?,
        [
            Some((0.0, 0.0, 200.0, 20.0)),
            Some((0.0, 20.0, 200.0, 20.0))
        ]
    );
    // Measured rows: the ratio derives the height from the list's 200pt cross size.
    let estimated = || EstimatedItemExtent::new(20.0).map(ListExtent::Estimated);
    assert_eq!(
        rows(estimated()?, 2.0)?,
        [
            Some((0.0, 0.0, 200.0, 100.0)),
            Some((0.0, 100.0, 200.0, 10.0))
        ]
    );
    // A derived extent past 2^24 points is refused: the row keeps its 20pt estimate,
    // is not drawn, and every painted edge stays finite.
    let [first, second] = rows(estimated()?, MIN_ASPECT_RATIO)?;
    assert_eq!(first, None);
    assert_eq!(second, Some((0.0, 20.0, 200.0, 10.0)));
    Ok(())
}

/// `[top, right, bottom, left]` insets of an absolute box: a percentage, or auto for
/// `None`.
fn stretched(edges: [Option<f64>; 4], mut style: Style) -> Style {
    let edge = |value: Option<f64>| {
        value.map_or(tansy_core::SignedLength::Auto, |value| {
            tansy_core::SignedLength::Percent(Finite::new(value).expect("inset"))
        })
    };
    style.position = Some(tansy_core::Position::Absolute);
    style.inset = Some(Edges::from(edges.map(edge)));
    style
}

/// The growth `style` passes on from `growth`, with its width and ratio after bounding.
fn passed(style: &Style, growth: f64) -> (Option<Length>, Option<f64>, f64) {
    let (bounded, next) = crate::style::bounded_percentages(style, growth);
    (
        bounded.width,
        bounded.aspect_ratio.map(AspectRatio::get),
        next,
    )
}

#[test]
fn a_node_passes_on_the_product_of_its_growth_factors() {
    // A 300% width derives a height twice as large: 2 × 3 × 2.
    let percent_and_ratio = Style {
        width: Some(percent(300.0)),
        aspect_ratio: Some(ratio(0.5)),
        ..Style::default()
    };
    assert_eq!(
        passed(&percent_and_ratio, 2.0),
        (Some(percent(300.0)), Some(0.5), 12.0)
    );
    // Insets stretch the width to twice the containing block's, and the ratio derives a
    // height four times that.
    let inset_and_ratio = stretched([None, Some(-50.0), None, Some(-50.0)], ratio_style(0.25));
    assert_eq!(passed(&inset_and_ratio, 1.0), (None, Some(0.25), 8.0));
    // An inset stretch and a percentage multiply too, though they size different axes:
    // the rule is conservative.
    let inset_and_percent = stretched(
        [Some(-100.0), None, Some(-100.0), None],
        Style {
            width: Some(percent(300.0)),
            ..Style::default()
        },
    );
    assert_eq!(
        passed(&inset_and_percent, 1.0),
        (Some(percent(300.0)), None, 9.0)
    );
    // Insets in both axes stretch different axes, so the larger stretch counts.
    let both_axes = stretched(
        [Some(-100.0), Some(-50.0), Some(-100.0), Some(-50.0)],
        Style::default(),
    );
    assert_eq!(passed(&both_axes, 1.0), (None, None, 3.0));
    // A factor at or below one never lowers the growth: insets that shrink an auto
    // width to half, inverted insets, a 50% width and a square ratio.
    for style in [
        stretched([None, Some(25.0), None, Some(25.0)], ratio_style(1.0)),
        stretched([None, Some(80.0), None, Some(80.0)], ratio_style(4.0)),
        Style {
            width: Some(percent(50.0)),
            aspect_ratio: Some(ratio(1.0)),
            ..Style::default()
        },
    ] {
        let expected = style.aspect_ratio.map_or(1.0, AspectRatio::get) * 2.0;
        assert_eq!(passed(&style, 2.0).2, expected, "{style:?}");
    }
}

/// 2^12 and 2^13: each factor alone is within the bound, a product of two is not.
const TWO_POW_12: f64 = 4096.0;
const TWO_POW_13: f64 = 8192.0;

#[test]
fn past_the_bound_the_later_factor_drops_in_inset_ratio_percent_order() {
    // Inset stretch 2^13 on the vertical axis.
    let inset = |style: Style| stretched([Some(-409_550.0), None, Some(-409_550.0), None], style);
    let wide = Style {
        width: Some(percent(TWO_POW_12 * 100.0)),
        ..Style::default()
    };
    let wide_and_ratio = Style {
        aspect_ratio: Some(ratio(TWO_POW_13.recip())),
        ..wide.clone()
    };
    // Each factor alone is admitted.
    assert_eq!(
        passed(&wide, 1.0),
        (Some(percent(TWO_POW_12 * 100.0)), None, TWO_POW_12)
    );
    assert_eq!(
        passed(&ratio_style(TWO_POW_13.recip()), 1.0),
        (None, Some(TWO_POW_13.recip()), TWO_POW_13)
    );
    assert_eq!(passed(&inset(Style::default()), 1.0).2, TWO_POW_13);
    // A ratio and a percentage whose product is 2^25: the ratio stays and the
    // percentage becomes 100%.
    assert_eq!(
        passed(&wide_and_ratio, 1.0),
        (Some(percent(100.0)), Some(TWO_POW_13.recip()), TWO_POW_13)
    );
    // An inset stretch and a percentage: the insets stay, the percentage becomes 100%.
    let (bounded, next) = crate::style::bounded_percentages(&inset(wide.clone()), 1.0);
    assert_eq!(
        (bounded.inset, bounded.width, next),
        (inset(wide).inset, Some(percent(100.0)), TWO_POW_13)
    );
    // An inset stretch and a ratio: the insets stay, the ratio goes.
    let (bounded, next) =
        crate::style::bounded_percentages(&inset(ratio_style(TWO_POW_13.recip())), 1.0);
    assert_eq!(
        (bounded.inset, bounded.aspect_ratio, next),
        (inset(Style::default()).inset, None, TWO_POW_13)
    );
}

/// Attaches `styles` as a chain under the root, 11 the outermost, and lays it out;
/// returns each level's bounds after checking every recorded growth (the fold
/// `propagate_growth` makes down the path) is within the bound.
fn laid_out_chain(styles: Vec<Style>) -> Result<Vec<Placed>, Box<dyn Error>> {
    let mut growth = 1.0;
    for style in &styles {
        growth = crate::style::bounded_percentages(style, growth).1;
        assert!(growth <= tansy_core::MAX_MAGNITUDE, "{growth}");
    }
    let mut ops = Vec::new();
    let mut parent = 0;
    for (number, style) in (11..).zip(styles) {
        ops.extend([create(number, styled(style)), attach(parent, number)]);
        parent = number;
    }
    let mut native = Headless::new()?;
    apply(&mut native, ops)?;
    (11..=parent)
        .map(|number| bounds(&mut native, number))
        .collect()
}

/// Every percentage base in these chains is at most the window's 640pt width, so a
/// size within the growth bound is at most 640pt × 2^24.
fn within_the_bound(levels: &[Placed]) -> bool {
    levels.iter().all(|&level| {
        finite(level) && f64::from(level.2.max(level.3)) <= 640.0 * tansy_core::MAX_MAGNITUDE
    })
}

#[test]
fn compounding_percentages_and_ratios_stay_within_the_growth_bound() -> TestResult {
    // Odd levels take a width of 2^12 × their parent's and derive a height 2^12 times
    // that; even levels take a height of 2^12 × their parent's and derive a width 2^12
    // times that. Each derived axis is its parent's main axis and the next level's
    // percentage base, so every level multiplies the size its child reads by both.
    let share = Some(percent(TWO_POW_12 * 100.0));
    let styles = (1..=3)
        .map(|level| {
            let derives_height = level % 2 == 1;
            Style {
                direction: Some(if derives_height {
                    Direction::Row
                } else {
                    Direction::Column
                }),
                align: Some(tansy_core::Align::Start),
                shrink: Some(NonNegative::ZERO),
                width: share.filter(|_| derives_height),
                height: share.filter(|_| !derives_height),
                aspect_ratio: Some(ratio(if derives_height {
                    TWO_POW_12.recip()
                } else {
                    TWO_POW_12
                })),
                ..Style::default()
            }
        })
        .collect();
    let levels = laid_out_chain(styles)?;
    assert!(within_the_bound(&levels), "{levels:?}");
    // The first level spends the whole bound: a 2^12 share of 640pt, 2^12 times as tall.
    assert_eq!(
        levels.first(),
        Some(&(0.0, 0.0, 640.0 * 4096.0, 640.0 * 16_777_216.0))
    );
    Ok(())
}

#[test]
fn a_later_level_keeps_its_ratio_and_loses_the_percentage_the_bound_cannot_take() -> TestResult {
    // The outer level spends 2^12; the inner one's ratio (2^6) and percentage (2^8)
    // each fit in what is left, but not both.
    let outer = Style {
        width: Some(percent(TWO_POW_12 * 100.0)),
        height: Some(points(10.0)),
        align: Some(tansy_core::Align::Start),
        ..Style::default()
    };
    let inner = Style {
        width: Some(percent(25_600.0)),
        aspect_ratio: Some(ratio(64.0_f64.recip())),
        shrink: Some(NonNegative::ZERO),
        ..Style::default()
    };
    let levels = laid_out_chain(vec![outer, inner])?;
    assert!(within_the_bound(&levels), "{levels:?}");
    // The inner width is 100% of the outer's, and its height 2^6 times that.
    assert_eq!(
        levels,
        [
            (0.0, 0.0, 640.0 * 4096.0, 10.0),
            (0.0, 0.0, 640.0 * 4096.0, 640.0 * 4096.0 * 64.0)
        ]
    );
    Ok(())
}

#[test]
fn a_ratio_on_a_stretched_absolute_box_stays_within_the_growth_bound() -> TestResult {
    // Left and right insets stretch the width to 2^13 × the 640pt container's, and the
    // ratio would derive a height 2^13 times that: 640pt × 2^26 in all. Each fits the
    // bound alone, so the ratio, which comes second, is dropped.
    let container = sized(640.0, 480.0);
    let stretched = stretched(
        [None, Some(-409_550.0), None, Some(-409_550.0)],
        Style {
            min_height: Some(points(10.0)),
            ..ratio_style(TWO_POW_13.recip())
        },
    );
    let levels = laid_out_chain(vec![container, stretched])?;
    assert!(within_the_bound(&levels), "{levels:?}");
    assert_eq!(
        levels.get(1),
        Some(&(-640.0 * 4095.5, 0.0, 640.0 * 8192.0, 10.0))
    );
    Ok(())
}

/// Mounts a list of `extent` whose row (11) derives its height from the list's 200pt
/// width through a 2^-12 ratio, and whose row child (12) takes a height of 2^12 × the
/// row's and derives a width 2^12 times that.
fn ratio_row_ops(extent: ListExtent) -> Vec<Op> {
    vec![
        create(10, list(extent)),
        attach(0, 10),
        create(
            11,
            styled(Style {
                align: Some(tansy_core::Align::Start),
                ..ratio_style(TWO_POW_12.recip())
            }),
        ),
        attach(10, 11),
        create(
            12,
            styled(Style {
                height: Some(percent(TWO_POW_12 * 100.0)),
                aspect_ratio: Some(ratio(TWO_POW_12)),
                shrink: Some(NonNegative::ZERO),
                ..Style::default()
            }),
        ),
        attach(11, 12),
    ]
}

fn estimated() -> Result<ListExtent, Box<dyn Error>> {
    Ok(ListExtent::Estimated(EstimatedItemExtent::new(20.0)?))
}

fn fixed() -> Result<ListExtent, Box<dyn Error>> {
    Ok(ListExtent::Fixed(ItemExtent::new(20.0)?))
}

/// Bounds of the row (11) and its child (12).
fn row_and_child(native: &mut Headless) -> Result<Vec<Placed>, Box<dyn Error>> {
    Ok(vec![bounds(native, 11)?, bounds(native, 12)?])
}

#[test]
fn a_measured_rows_ratio_counts_toward_its_subtrees_growth_bound() -> TestResult {
    let mut native = Headless::new()?;
    apply(&mut native, ratio_row_ops(estimated()?))?;
    let levels = row_and_child(&mut native)?;
    assert!(within_the_bound(&levels), "{levels:?}");
    // The row spends 2^12 and the child's ratio the other 2^12, so the child's
    // percentage becomes 100%: its height is the row's, its width 2^12 times that.
    assert_eq!(
        levels,
        [
            (0.0, 0.0, 200.0, 200.0 * 4096.0),
            (0.0, 0.0, 200.0 * 16_777_216.0, 200.0 * 4096.0)
        ]
    );
    Ok(())
}

#[test]
fn a_measured_rows_own_percentage_counts_though_the_list_overrides_it() -> TestResult {
    // The row's 2^12 width is overridden by the list's 200pt cross size, but the bound
    // is conservative and counts it like any node's, so the child's 2^13 width, past
    // 2^24 with it, becomes 100%.
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            create(10, list(estimated()?)),
            attach(0, 10),
            create(
                11,
                styled(Style {
                    width: Some(percent(TWO_POW_12 * 100.0)),
                    ..Style::default()
                }),
            ),
            attach(10, 11),
            create(
                12,
                styled(Style {
                    width: Some(percent(TWO_POW_13 * 100.0)),
                    height: Some(points(10.0)),
                    ..Style::default()
                }),
            ),
            attach(11, 12),
        ],
    )?;
    assert_eq!(
        row_and_child(&mut native)?,
        [(0.0, 0.0, 200.0, 10.0), (0.0, 0.0, 200.0, 10.0)]
    );
    Ok(())
}

#[test]
fn a_fixed_rows_ignored_ratio_leaves_its_subtrees_growth_alone() -> TestResult {
    let mut native = Headless::new()?;
    apply(&mut native, ratio_row_ops(fixed()?))?;
    // The 20pt row ignores its ratio, so the child keeps both factors: 2^12 × 20pt
    // tall and 2^12 times that wide.
    assert_eq!(
        row_and_child(&mut native)?,
        [
            (0.0, 0.0, 200.0, 20.0),
            (0.0, 0.0, 20.0 * 16_777_216.0, 20.0 * 4096.0)
        ]
    );
    Ok(())
}

#[test]
fn a_rows_growth_follows_its_list_mode_and_ratio_across_commits() -> TestResult {
    let patch_list = |extent: ListExtent| Op::Patch {
        id: node(10),
        props: PropsPatch {
            list: Some(Box::new(tansy_core::Patch::Set(ListConfig {
                extent,
                ..*list(extent).list.expect("list config")
            }))),
            ..PropsPatch::default()
        },
    };
    let fresh = |extent: ListExtent| -> Result<Vec<Placed>, Box<dyn Error>> {
        let mut native = Headless::new()?;
        apply(&mut native, ratio_row_ops(extent))?;
        row_and_child(&mut native)
    };
    let mut native = Headless::new()?;
    apply(&mut native, ratio_row_ops(fixed()?))?;
    // Fixed to measured and back: the row's own factors start and stop counting.
    apply(&mut native, vec![patch_list(estimated()?)])?;
    assert_eq!(row_and_child(&mut native)?, fresh(estimated()?)?);
    apply(&mut native, vec![patch_list(fixed()?)])?;
    assert_eq!(row_and_child(&mut native)?, fresh(fixed()?)?);
    // A measured row whose ratio becomes square passes its child the list's growth
    // again: the child's 2^12 share is admitted, 2^12 × the row's 200pt.
    apply(&mut native, vec![patch_list(estimated()?)])?;
    apply(
        &mut native,
        vec![Op::Patch {
            id: node(11),
            props: PropsPatch {
                style: tansy_core::Patch::Set(
                    Style {
                        align: Some(tansy_core::Align::Start),
                        ..ratio_style(1.0)
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        row_and_child(&mut native)?,
        [
            (0.0, 0.0, 200.0, 200.0),
            (0.0, 0.0, 200.0 * 16_777_216.0, 200.0 * 4096.0)
        ]
    );
    Ok(())
}
