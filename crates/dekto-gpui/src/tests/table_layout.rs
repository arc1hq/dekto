//! Table column mirror (TB-2) through the production element in GPUI's test window:
//! body cells take the header split's laid-out pane geometry in the same frame, under
//! divider drags, window resizes, requests, scrolling and header pane visibility, and
//! only the cells of columns that moved are restyled.
use super::support::{TestWindow, test_window_harness};
use super::{fixtures::*, *};
use dekto_core::{
    Color, Direction, ItemExtent, ListAxis, ListConfig, ListExtent, Overscan, Patch, PropsPatch,
    Split, SplitPane, SplitPaneRequest, SplitPriority, SplitThickness, Table, TableCell,
    ViewDeclarations, ViewPatch,
};

const TABLE: u64 = 65_536;

const HEADER: u64 = 65_537;

/// Header panes are `PANE + column`.
const PANE: u64 = 65_540;

const BODY: u64 = 65_600;

/// Row `index` is `ROW + index * 16`; its cell of column `column` follows it at
/// `+ 1 + column`, so creating rows and cells in order keeps identities increasing.
const ROW: u64 = 100_000;

/// Nodes created after the table, outside its rows.
const EXTRA: u64 = 50_000_000;

const FILL: Color = Color {
    r: 0,
    g: 200,
    b: 0,
    a: 255,
};

const PATCHED: Color = Color {
    r: 200,
    g: 0,
    b: 0,
    a: 255,
};

fn finite(value: f64) -> dekto_core::Finite {
    dekto_core::Finite::new(value).expect("fixture margin")
}

fn row(index: u64) -> u64 {
    ROW + index * 16
}

fn cell(index: u64, column: u64) -> u64 {
    debug_assert!(column < 15);
    row(index) + 1 + column
}

/// A header pane of `size` points, at least 20, with holding `priority`.
fn pane(size: f64, priority: u16, collapsible: bool) -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        view: ViewDeclarations {
            split_pane: Some(SplitPane {
                min: number(20.0),
                max: None,
                priority: SplitPriority::new(priority)?,
                collapsible,
                default_size: Some(number(size)),
                default_collapsed: false,
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    })
}

fn header_split(subscribed: bool) -> Result<Split, Box<dyn Error>> {
    Ok(Split {
        direction: Direction::Row,
        thickness: SplitThickness::new(1.0)?,
        divider_color: Color::from([0, 0, 0, 25]).into(),
        split_change: subscribed,
        ..Split::default()
    })
}

fn header(subscribed: bool) -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        view: ViewDeclarations {
            split: Some(header_split(subscribed)?),
            ..ViewDeclarations::default()
        }
        .into(),
        style: Style {
            height: Some(points(28.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    })
}

fn list() -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            axis: ListAxis::Vertical,
            extent: ListExtent::Fixed(ItemExtent::new(24.0)?),
            overscan: Some(Overscan::new(0.0)?),
            windowed: false,
            row_metadata: dekto_core::ListMetadata::default(),
            stick_to_end: false,
        })),
        style: Style {
            grow: Some(number(1.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    })
}

/// A cell under header column `column`, with a style the override must not keep.
fn cell_props(column: u32, style: Style) -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        view: ViewDeclarations {
            table_cell: Some(TableCell::new(column)?),
            ..ViewDeclarations::default()
        }
        .into(),
        style: style.into(),
        ..Props::default()
    })
}

fn filled() -> Style {
    Style {
        background: Some(FILL.into()),
        // Geometry the native override owns.
        width: Some(points(5.0)),
        margin: Some(dekto_core::Edges {
            right: dekto_core::MarginEdge::Auto,
            ..super::support::margins([finite(3.0), finite(0.0), finite(0.0), finite(9.0)])
        }),
        ..Style::default()
    }
}

/// The table's shape: optional width (stretched to the window otherwise), header
/// panes as (size, priority, collapsible), and each row's cell columns in child order.
struct Shape {
    width: Option<f64>,
    panes: Vec<(f64, u16, bool)>,
    rows: Vec<Vec<u64>>,
    subscribed: bool,
}

impl Shape {
    /// 200 + 1 + 150 + 1 + 249 across 601 points, `rows` rows of all three cells.
    fn three(rows: u64) -> Self {
        Self {
            width: Some(601.0),
            panes: vec![
                (200.0, 250, false),
                (150.0, 250, false),
                (249.0, 250, false),
            ],
            rows: (0..rows).map(|_| vec![0, 1, 2]).collect(),
            subscribed: true,
        }
    }

    fn ops(&self) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut style = Style {
            height: Some(points(300.0)),
            ..Style::default()
        };
        if let Some(width) = self.width {
            style.width = Some(points(width));
        }
        let mut ops = vec![
            view(
                TABLE,
                Props {
                    view: ViewDeclarations {
                        table: Some(Table::default()),
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    style: style.into(),
                    ..Props::default()
                },
            ),
            append(0, TABLE),
            view(HEADER, header(self.subscribed)?),
            append(TABLE, HEADER),
        ];
        for (column, &(size, priority, collapsible)) in (0_u64..).zip(&self.panes) {
            ops.push(view(PANE + column, pane(size, priority, collapsible)?));
            ops.push(append(HEADER, PANE + column));
        }
        ops.push(view(BODY, list()?));
        ops.push(append(TABLE, BODY));
        for (index, columns) in (0_u64..).zip(&self.rows) {
            ops.push(view(row(index), Props::default()));
            ops.push(append(BODY, row(index)));
            let mut created = columns.clone();
            created.sort_unstable();
            for &column in &created {
                let column_u32 = u32::try_from(column)?;
                ops.push(view(cell(index, column), cell_props(column_u32, filled())?));
            }
            for &column in columns {
                ops.push(append(row(index), cell(index, column)));
            }
        }
        Ok(ops)
    }
}

struct Window {
    base: TestWindow,
}

test_window_harness!(Window);

impl Window {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut window = Self {
            base: TestWindow::open(app).parking(),
        };
        window.commit(ops)?;
        Ok(window)
    }

    /// [`TestWindow::wheel`] by `-distance` at a fixed point over the body, then
    /// settles the executor.
    fn wheel(&mut self, distance: f32) {
        self.base.wheel((10.0, 100.0), -distance);
        self.cx.run_until_parked();
    }

    /// The table's work counters, not the renderer's [`TestWindow::counters`].
    fn counters(&mut self) -> crate::retained::TableCounters {
        self.read(|surface| surface.renderer.table_counters())
    }

    fn registry(&mut self) -> TableRegistry {
        self.read(|surface| surface.renderer.table_registry())
    }

    /// Rows the body has realized this frame.
    fn realized(&mut self) -> Vec<NodeId> {
        self.read(|surface| surface.renderer.list_window(id(BODY)))
    }

    /// The painted (x, width) of a node, in logical points.
    fn span(&mut self, node: u64) -> Result<(f32, f32), String> {
        self.painted(node)
            .map(|bounds| (f32::from(bounds.origin.x), f32::from(bounds.size.width)))
            .ok_or_else(|| format!("{node} was not painted"))
    }

    /// Fails unless every realized row's cell of each listed column spans exactly
    /// what header pane `panes[column]` spans in the latest frame.
    fn aligned(&mut self, panes: &[u64], columns: &[u64]) -> TestResult {
        let rows = self.realized();
        if rows.is_empty() {
            return Err("no realized rows".into());
        }
        for row_id in rows {
            let index = (row_id.get() - ROW) / 16;
            for &column in columns {
                let Some(&pane) = panes.get(usize::try_from(column)?) else {
                    return Err(format!("no pane for column {column}").into());
                };
                let header = self.span(pane)?;
                let body = self.span(cell(index, column))?;
                if header != body {
                    return Err(format!(
                        "row {index} column {column}: header {header:?} body {body:?}"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    fn aligned_three(&mut self) -> TestResult {
        self.aligned(&[PANE, PANE + 1, PANE + 2], &[0, 1, 2])
    }
}

fn request(node: u64, size: Option<f64>, collapsed: Option<bool>) -> Result<Op, Box<dyn Error>> {
    Ok(Op::SetSplitPane(SplitPaneRequest::new(
        id(node),
        size.map(number),
        collapsed,
    )?))
}

fn realized_count(window: &mut Window) -> Result<u64, Box<dyn Error>> {
    Ok(u64::try_from(window.realized().len())?)
}

#[test]
fn header_and_body_columns_match_in_every_frame_of_a_divider_drag() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, Shape::three(20).ops()?)?;
    window.aligned_three()?;
    assert_eq!(window.span(cell(0, 1))?, (201.0, 150.0));
    let rows = realized_count(&mut window)?;
    // 272 points of body at 24 points per row, no overscan.
    assert_eq!(rows, 12);
    window.press((200.0, 14.0));
    for x in [190.0, 180.0, 121.25, 60.0, 260.0, 330.0] {
        let before = window.counters();
        window.drag((x, 14.0));
        window.aligned_three()?;
        // Exactly the two columns beside the divider move: 2 cells per row.
        assert_eq!(
            window.counters().cell_restyles - before.cell_restyles,
            2 * rows,
            "drag tick to {x}"
        );
    }
    // The second pane hit its 20-point minimum.
    assert_eq!(window.span(PANE + 1)?, (331.0, 20.0));
    // A move that changes nothing restyles nothing.
    let before = window.counters();
    window.drag((400.0, 14.0));
    window.aligned_three()?;
    assert_eq!(window.counters().cell_restyles, before.cell_restyles);
    window.release((400.0, 14.0));
    window.aligned_three()?;
    // The other divider moves the other pair.
    let divider = window.span(PANE + 2)?.0 - 1.0;
    window.press((divider, 14.0));
    let before = window.counters();
    window.drag((divider + 30.0, 14.0));
    window.aligned_three()?;
    assert_eq!(
        window.counters().cell_restyles - before.cell_restyles,
        2 * rows
    );
    window.release((divider + 30.0, 14.0));
    Ok(())
}

#[test]
fn a_last_column_drag_keeps_header_and_body_aligned_restyling_only_moved_columns() -> TestResult {
    let mut shape = Shape::three(20);
    // As JS Table declares it: the last column holds least.
    if let Some(last) = shape.panes.last_mut() {
        last.1 = 249;
    }
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, shape.ops()?)?;
    window.commit(vec![Op::Patch {
        id: id(HEADER),
        props: PropsPatch {
            view: ViewPatch {
                split: Patch::Set(Split {
                    drag: dekto_core::DividerDrag::Last,
                    divider_inset: number(6.0),
                    ..header_split(true)?
                }),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    window.aligned_three()?;
    let rows = realized_count(&mut window)?;
    window.press((200.0, 14.0));
    for (x, first, last) in [
        (150.0, 150.0, 299.0),
        (100.0, 100.0, 349.0),
        (260.0, 260.0, 189.0),
    ] {
        let before = window.counters();
        window.drag((x, 14.0));
        window.aligned_three()?;
        assert_eq!(window.span(PANE)?, (0.0, first));
        assert_eq!(window.span(PANE + 1)?, (first + 1.0, 150.0));
        assert_eq!(window.span(PANE + 2)?, (first + 152.0, last));
        // The dragged column and the last resize and the middle one shifts: every
        // cell of a row moves, and nothing else is restyled.
        assert_eq!(
            window.counters().cell_restyles - before.cell_restyles,
            3 * rows,
            "drag tick to {x}"
        );
    }
    window.release((260.0, 14.0));
    window.aligned_three()?;
    // The divider before the last column trades only the two columns beside it.
    window.press((411.0, 14.0));
    let before = window.counters();
    window.drag((381.0, 14.0));
    window.aligned_three()?;
    assert_eq!(window.span(PANE + 1)?, (261.0, 120.0));
    assert_eq!(window.span(PANE + 2)?, (382.0, 219.0));
    assert_eq!(
        window.counters().cell_restyles - before.cell_restyles,
        2 * rows
    );
    window.release((381.0, 14.0));
    Ok(())
}

#[test]
fn a_window_resize_restyles_only_the_columns_that_absorb_it() -> TestResult {
    // The last column holds at 249 against 250, as JS Table defaults it.
    for (priorities, moved) in [([250, 250, 249], 1), ([250, 250, 250], 3)] {
        let mut shape = Shape::three(20);
        shape.width = None;
        for (pane, priority) in shape.panes.iter_mut().zip(priorities) {
            pane.1 = priority;
        }
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, shape.ops()?)?;
        window.cx.simulate_resize(size(px(800.0), px(600.0)));
        window.cx.run_until_parked();
        window.aligned_three()?;
        let rows = realized_count(&mut window)?;
        let before = window.counters();
        window.cx.simulate_resize(size(px(900.0), px(600.0)));
        window.cx.run_until_parked();
        window.aligned_three()?;
        let header = window.span(HEADER)?;
        assert_eq!(header, (0.0, 900.0));
        assert_eq!(
            window.counters().cell_restyles - before.cell_restyles,
            moved * rows,
            "priorities {priorities:?}"
        );
    }
    Ok(())
}

#[test]
fn a_set_split_pane_request_realigns_the_body() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, Shape::three(5).ops()?)?;
    window.commit(vec![request(PANE, Some(100.0), None)?])?;
    window.aligned_three()?;
    assert_eq!(window.span(cell(0, 0))?, (0.0, 100.0));
    Ok(())
}

#[test]
fn reverse_order_and_missing_cells_still_align() -> TestResult {
    let mut shape = Shape::three(4);
    shape.rows = vec![vec![2, 1, 0], vec![0, 2], vec![2, 0], vec![1]];
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, shape.ops()?)?;
    for (index, columns) in [
        (0, vec![0, 1, 2]),
        (1, vec![0, 2]),
        (2, vec![0, 2]),
        (3, vec![1]),
    ] {
        for column in columns {
            assert_eq!(
                window.span(cell(index, column))?,
                window.span(PANE + column)?,
                "row {index} column {column}"
            );
        }
    }
    // The missing middle cell leaves its column empty: the row paints two fills.
    let row_one = window.painted(row(1)).ok_or("row 1 painted")?;
    let fills: Vec<_> = window
        .cx
        .update(|window, _| window.painted_quads())
        .into_iter()
        .filter(|quad| {
            quad.background == gpui::Hsla::from(gpui::rgb(0x0000_c800)).into()
                && (quad.bounds.origin.y.0 / 2.0 - f32::from(row_one.origin.y)).abs() < 0.5
        })
        .map(|quad| quad.bounds.origin.x.0 / 2.0)
        .collect();
    assert_eq!(fills, [0.0, 352.0]);
    Ok(())
}

#[test]
fn out_of_range_and_collapsed_columns_are_zero_wide_at_the_content_end() -> TestResult {
    let mut shape = Shape::three(3);
    shape.panes = vec![(200.0, 250, false), (150.0, 250, false), (249.0, 250, true)];
    shape.rows = vec![vec![0, 1, 2, 7], vec![0, 1, 2, 3], vec![0, 1, 2]];
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, shape.ops()?)?;
    let end = (601.0, 0.0);
    assert_eq!(window.span(cell(0, 7))?, end);
    assert_eq!(window.span(cell(1, 3))?, end);
    window.commit(vec![request(PANE + 2, None, Some(true))?])?;
    window.aligned(&[PANE, PANE + 1], &[0, 1])?;
    for index in 0..3 {
        assert_eq!(window.span(cell(index, 2))?, end, "row {index}");
    }
    window.commit(vec![request(PANE + 2, None, Some(false))?])?;
    window.aligned_three()?;
    Ok(())
}

#[test]
fn misplaced_cells_are_inert_and_a_reset_table_releases_its_cells() -> TestResult {
    let own = || Style {
        width: Some(points(50.0)),
        height: Some(points(10.0)),
        ..Style::default()
    };
    let mut ops = Shape::three(2).ops()?;
    // Under a plain View.
    ops.extend([
        view(EXTRA, styled(Style::default())),
        append(0, EXTRA),
        view(EXTRA + 1, cell_props(0, own())?),
        append(EXTRA, EXTRA + 1),
    ]);
    // In a row of a list that is no table's body.
    let mut other = list()?;
    other.style = sized(300.0, 100.0).into();
    ops.extend([
        view(EXTRA + 2, other),
        append(0, EXTRA + 2),
        view(EXTRA + 3, Props::default()),
        append(EXTRA + 2, EXTRA + 3),
        view(EXTRA + 4, cell_props(0, own())?),
        append(EXTRA + 3, EXTRA + 4),
    ]);
    // Nested below an active cell.
    ops.extend([
        view(EXTRA + 5, cell_props(1, own())?),
        append(cell(0, 2), EXTRA + 5),
        // Inside a header pane: three parent steps reach the table, not via its body.
        view(EXTRA + 6, cell_props(2, own())?),
        append(PANE, EXTRA + 6),
    ]);
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, ops)?;
    window.aligned_three()?;
    assert_eq!(window.span(EXTRA + 1)?, (0.0, 50.0));
    assert_eq!(window.span(EXTRA + 4)?, (0.0, 50.0));
    // The nested cell sits at its parent cell's start, not under column 1.
    assert_eq!(window.span(EXTRA + 5)?, (window.span(cell(0, 2))?.0, 50.0));
    assert_eq!(window.span(EXTRA + 6)?, (0.0, 50.0));
    assert_eq!(
        window.registry(),
        TableRegistry {
            tables: 1,
            cells: 6
        }
    );
    // Resetting the declaration makes every cell inert at once.
    window.commit(vec![Op::Patch {
        id: id(TABLE),
        props: PropsPatch {
            view: ViewPatch {
                table: Patch::Reset,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(
        window.registry(),
        TableRegistry {
            tables: 0,
            cells: 0
        }
    );
    // Back in flow: the app's 5-point width and 9-point leading margin.
    assert_eq!(window.span(cell(0, 1))?, (9.0, 5.0));
    Ok(())
}

#[test]
fn a_cell_style_patch_keeps_the_override_and_the_apps_padding_and_color() -> TestResult {
    let mut ops = Shape::three(2).ops()?;
    ops.extend([
        view(EXTRA, styled(sized(10.0, 10.0))),
        append(cell(0, 1), EXTRA),
    ]);
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, ops)?;
    let before = window.counters();
    window.commit(vec![Op::Patch {
        id: id(cell(0, 1)),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    background: Some(PATCHED.into()),
                    width: Some(points(999.0)),
                    padding: Some(dekto_core::Edges {
                        top: number(2.0),
                        right: number(0.0),
                        bottom: number(0.0),
                        left: number(7.0),
                    }),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.counters().cell_styles - before.cell_styles, 1);
    window.aligned_three()?;
    let cell_box = window.painted(cell(0, 1)).ok_or("cell painted")?;
    let inner = window.painted(EXTRA).ok_or("inner painted")?;
    assert_eq!(
        inner.origin,
        point(cell_box.origin.x + px(7.0), cell_box.origin.y + px(2.0))
    );
    // The cell fills its 24-point row and paints the app's new colour.
    assert_eq!(cell_box.size.height, px(24.0));
    let patched = window
        .cx
        .update(|window, _| window.painted_quads())
        .into_iter()
        .filter(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x00c8_0000)).into())
        .count();
    assert_eq!(patched, 1);
    Ok(())
}

#[test]
fn rows_realized_after_a_drag_align_on_their_first_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, Shape::three(10_000).ops()?)?;
    window.press((200.0, 14.0));
    window.drag((150.0, 14.0));
    window.release((150.0, 14.0));
    window.aligned_three()?;
    // Scrolling realizes rows nobody styled before, in steps and to the very end.
    for distance in [100.0, 2_400.0, 1_000_000.0] {
        window.wheel(distance);
        window.aligned_three()?;
    }
    assert!(window.realized().contains(&id(row(9_999))));
    // Only realized cells are registered, never the 30,000 mounted ones.
    let rows = window.realized().len();
    assert_eq!(
        window.registry(),
        TableRegistry {
            tables: 1,
            cells: 3 * rows
        }
    );
    Ok(())
}

#[test]
fn surfaces_without_tables_do_no_table_work() -> TestResult {
    let shape = Shape::three(20);
    let mut app = TestAppContext::single();
    let mut ops = shape.ops()?;
    // The same header and body, under a plain View instead of a table.
    let Some(Op::Create { kind, .. }) = ops.first_mut() else {
        unreachable!("the table is created first");
    };
    *kind = Kind::View(styled(sized(601.0, 300.0)));
    let mut window = Window::new(&mut app, ops)?;
    window.press((200.0, 14.0));
    window.drag((150.0, 14.0));
    window.release((150.0, 14.0));
    window.wheel(100.0);
    assert_eq!(window.counters(), crate::retained::TableCounters::default());
    assert_eq!(
        window.registry(),
        TableRegistry {
            tables: 0,
            cells: 0
        }
    );
    // Cells keep their own 5-point width.
    assert_eq!(window.span(cell(5, 1))?, (9.0, 5.0));
    Ok(())
}

#[test]
fn a_drag_with_no_js_responder_still_realigns_the_body() -> TestResult {
    let mut shape = Shape::three(20);
    shape.subscribed = false;
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, shape.ops()?)?;
    window.events.take();
    window.press((200.0, 14.0));
    for x in [180.0, 160.0, 140.0] {
        window.drag((x, 14.0));
        window.aligned_three()?;
    }
    window.release((140.0, 14.0));
    window.aligned_three()?;
    assert_eq!(window.span(cell(3, 0))?, (0.0, 140.0));
    // Nothing reached JS, and no commit was needed.
    assert!(window.events.take().is_empty());
    Ok(())
}

#[test]
fn hidden_header_panes_shift_the_columns_and_unhiding_restores_them() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, Shape::three(5).ops()?)?;
    window.commit(vec![hide(PANE + 1, true)])?;
    // Column 1 now names the third pane; column 2 is out of range.
    window.aligned(&[PANE, PANE + 2], &[0, 1])?;
    for index in 0..5 {
        assert_eq!(window.span(cell(index, 2))?, (601.0, 0.0));
    }
    window.commit(vec![hide(PANE + 1, false)])?;
    window.aligned_three()?;
    Ok(())
}

#[test]
fn a_table_in_a_list_row_takes_its_header_s_columns_one_frame_later() -> TestResult {
    const OUTER: u64 = EXTRA;
    let wide = |width: f64| Style {
        width: Some(points(width)),
        height: Some(points(300.0)),
        ..Style::default()
    };
    let mut outer = list()?;
    let Some(config) = outer.list.as_mut() else {
        unreachable!("a list");
    };
    config.extent = ListExtent::Fixed(ItemExtent::new(300.0)?);
    outer.style = wide(601.0).into();
    let mut app = TestAppContext::single();
    let shape = Shape {
        width: None,
        ..Shape::three(5)
    };
    let mut ops = shape.ops()?;
    ops.extend([view(OUTER, outer), append(0, OUTER)]);
    ops.extend([remove(0, TABLE), append(OUTER, TABLE)]);
    let mut window = Window::new(&mut app, ops)?;
    for width in [601.0, 701.0, 501.0] {
        window.commit(vec![Op::Patch {
            id: id(OUTER),
            props: PropsPatch {
                style: Patch::Set(wide(width).into()),
                ..PropsPatch::default()
            },
        }])?;
        window.step(0);
        window.aligned_three()?;
        assert_eq!(window.step(0), 0);
    }
    Ok(())
}
