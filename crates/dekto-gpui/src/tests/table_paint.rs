//! Table stripes (TB-4) through the production element in GPUI's test window: one
//! rounded background per body row by visible-rank parity, on unmounted placeholders
//! and below the last row down to the viewport end, beneath selection fills and row
//! subtrees, from the SEL-COLOR palette, prepared once and reused by quiet frames.
use super::support::{TestWindow, test_window_harness};
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, StripeColors, TestReader};
use dekto_core::{
    Color, Direction, ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowsRequest,
    ListRun, ListSplice, Overscan, SelectionConfig, SelectionHighlight, SelectionMode,
    SelectionRange, Split, SplitPane, SplitPriority, SplitThickness, Table, ViewDeclarations,
};
use gpui::{Hsla, Quad, ScaledPixels};
use std::cell::Cell;

const TABLE: u64 = 65_536;

const HEADER: u64 = 65_537;

const PANE: u64 = 65_538;

pub(super) const BODY: u64 = 65_600;

/// A View outside the table, for commits that touch nothing in it.
const OTHER: u64 = 65_700;

/// Mounted row `index` is `ROW + index`.
const ROW: u64 = 100_000;

/// The header's height: the body starts this far down.
const TOP: f32 = 28.0;

/// The body's height: ten 24-point rows.
const VIEWPORT: f32 = 240.0;

const EXTENT: f32 = 24.0;

const EVEN: Hsla = gpui::hsla(0.1, 0.5, 0.5, 1.0);

const ODD: Hsla = gpui::hsla(0.2, 0.5, 0.5, 1.0);

const ACTIVE: Hsla = gpui::hsla(0.6, 0.8, 0.5, 1.0);

const INACTIVE: Hsla = gpui::hsla(0.0, 0.0, 0.8, 1.0);

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn palette(even: Hsla, odd: Hsla) -> SelectionColors {
    SelectionColors {
        content_active: ACTIVE,
        content_inactive: INACTIVE,
        stripes: StripeColors { even, odd },
        ..SelectionColors::FALLBACK
    }
}

/// What the page holds: a table (or the same header and body under a plain View),
/// and the body's rows.
#[derive(Clone, Copy)]
pub(super) struct Shape {
    /// `None` puts the header and body under a plain View, which is no table.
    alternating: Option<bool>,
    windowed: bool,
    count: u32,
    /// Rows `0..mounted` are mounted; the rest of a windowed body are placeholders.
    mounted: u32,
    selectable: bool,
    padding_bottom: f64,
    /// The body's `gap`, `row_gap` and `column_gap`.
    gaps: [Option<f64>; 3],
}

impl Shape {
    pub(super) fn table(count: u32, mounted: u32) -> Self {
        Self {
            alternating: Some(true),
            windowed: true,
            count,
            mounted,
            selectable: false,
            padding_bottom: 0.0,
            gaps: [None; 3],
        }
    }

    fn body(self) -> Result<Props, Box<dyn Error>> {
        let selection = self.selectable.then_some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        });
        Ok(Props {
            list: Some(Box::new(ListConfig {
                outline: false,
                reorder: false,
                selection,
                axis: ListAxis::Vertical,
                extent: ListExtent::Fixed(ItemExtent::new(f64::from(EXTENT))?),
                overscan: Some(Overscan::new(0.0)?),
                windowed: self.windowed,
                row_metadata: ListMetadata::default(),
                stick_to_end: false,
            })),
            focusable: true.into(),
            style: Style {
                gap: self.gaps[0].map(number),
                row_gap: self.gaps[1].map(number),
                column_gap: self.gaps[2].map(number),
                grow: Some(number(1.0)),
                padding: Some(dekto_core::Edges {
                    top: number(0.0),
                    right: number(0.0),
                    bottom: number(self.padding_bottom),
                    left: number(0.0),
                }),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        })
    }

    pub(super) fn ops(self) -> Result<Vec<Op>, Box<dyn Error>> {
        let table = self.alternating.map(|alternating| Table { alternating });
        let mut ops = vec![
            view(
                TABLE,
                Props {
                    view: ViewDeclarations {
                        table,
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    style: sized(200.0, f64::from(TOP + VIEWPORT)).into(),
                    ..Props::default()
                },
            ),
            append(0, TABLE),
            view(
                HEADER,
                Props {
                    view: ViewDeclarations {
                        split: Some(Split {
                            direction: Direction::Row,
                            thickness: SplitThickness::new(1.0)?,
                            divider_color: Color::from([0, 0, 0, 25]).into(),
                            split_change: false,
                            ..Split::default()
                        }),
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    style: Style {
                        height: Some(points(f64::from(TOP))),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(TABLE, HEADER),
            view(
                PANE,
                Props {
                    view: ViewDeclarations {
                        split_pane: Some(SplitPane {
                            min: number(20.0),
                            max: None,
                            priority: SplitPriority::new(250)?,
                            collapsible: false,
                            default_size: Some(number(200.0)),
                            default_collapsed: false,
                        }),
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(HEADER, PANE),
            view(BODY, self.body()?),
            append(TABLE, BODY),
            view(
                OTHER,
                Props {
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(0, OTHER),
        ];
        let mounted = if self.windowed {
            self.mounted
        } else {
            self.count
        };
        for index in 0..mounted {
            ops.push(view(ROW + u64::from(index), Props::default()));
            ops.push(append(BODY, ROW + u64::from(index)));
        }
        // Selectable lists declare their row space even when every row is mounted.
        if self.windowed || self.selectable {
            let runs = if mounted == 0 {
                vec![]
            } else {
                vec![ListRun {
                    start: 0,
                    count: mounted,
                }]
            };
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(BODY),
                1,
                self.count,
                runs.into(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: self.count,
                }]
                .into(),
            )?)));
        }
        Ok(ops)
    }
}

/// The renderer's stripe counters; the retained module does not export their type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    passes: u64,
    preparations: u64,
    boxes: u64,
}

struct Window {
    base: TestWindow,
    palette: Rc<Cell<SelectionColors>>,
}

test_window_harness!(Window);

impl Window {
    fn new(shape: Shape) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let palette = Rc::new(Cell::new(palette(EVEN, ODD)));
        let read = palette.clone();
        app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
        let mut window = Self {
            base: TestWindow::open_scaled(&mut app, 1.0).parking(),
            palette,
        };
        window.commit(shape.ops()?)?;
        Ok(window)
    }

    /// [`TestWindow::wheel`] by `-distance` at a fixed point over the body, then
    /// settles the executor.
    fn wheel(&mut self, distance: f32) {
        self.base.wheel((10.0, 100.0), -distance);
        self.cx.run_until_parked();
    }

    /// Clicks body row `row`, which selects it alone and focuses the body.
    fn click_row(&mut self, row: u16) {
        self.click((100.0, TOP + EXTENT * f32::from(row) + EXTENT / 2.0));
        self.cx.run_until_parked();
    }

    fn quads(&mut self) -> Vec<Quad> {
        self.cx.update(|window, _| window.painted_quads())
    }

    /// The latest frame's quads of `color`, in paint order.
    fn filled(&mut self, color: Hsla) -> Vec<Quad> {
        self.quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(color))
            .collect()
    }

    /// The latest frame's stripes that reach into the body's viewport, as (top,
    /// odd) in paint order, after checking each one's box and rounded ends.
    fn stripes(&mut self) -> Result<Vec<(f32, bool)>, String> {
        let (even, odd) = {
            let colors = self.palette.get().stripes;
            (colors.even, colors.odd)
        };
        let mut stripes = Vec::new();
        for quad in self.quads() {
            let color = quad.background.as_solid();
            if color != Some(even) && color != Some(odd) {
                continue;
            }
            let top = quad.bounds.origin.y.0;
            let height = quad.bounds.size.height.0;
            if top + height <= TOP || top >= TOP + VIEWPORT {
                continue;
            }
            if quad.bounds.origin.x != ScaledPixels(0.0)
                || quad.bounds.size.width != ScaledPixels(200.0)
                || height != EXTENT
                || quad.corner_radii.top_left != ScaledPixels(6.0)
                || quad.corner_radii.bottom_right != ScaledPixels(6.0)
            {
                return Err(format!("stripe box at {top}: {quad:?}"));
            }
            // Clipped to the body: nothing over the header.
            if quad.content_mask.bounds.origin.y != ScaledPixels(TOP) {
                return Err(format!("stripe at {top} clip: {:?}", quad.content_mask));
            }
            stripes.push((top, color == Some(odd)));
        }
        Ok(stripes)
    }

    fn counters(&mut self) -> Counts {
        self.read(|surface| {
            let counters = surface.renderer.stripe_counters();
            Counts {
                passes: counters.passes,
                preparations: counters.preparations,
                boxes: counters.boxes,
            }
        })
    }
}

/// Stripes at the pitch from `first_top`, starting at parity `first_odd`, `count` long.
fn expected(first_top: f32, first_odd: bool, count: u16) -> Vec<(f32, bool)> {
    (0..count)
        .map(|index| {
            (
                first_top + f32::from(index) * EXTENT,
                first_odd != (index % 2 == 1),
            )
        })
        .collect()
}

#[test]
fn a_first_click_selects_a_table_row_in_a_window_behind() -> TestResult {
    let mut window = Window::new(Shape {
        selectable: true,
        ..Shape::table(5, 5)
    })?;
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    let at = (100.0, TOP + EXTENT * 3.5);
    window.press_behind(at, Modifiers::default());
    window.activate();
    window.release(at);
    let ranges = window.read_with(|surface, cx| {
        let selection = surface.tree(cx).list_selection(id(BODY));
        selection.expect("a selectable table").ranges().to_vec()
    });
    assert_eq!(ranges, [SelectionRange { start: 3, count: 1 }]);
    assert_eq!(window.focus_target(), Some(id(BODY)));
    Ok(())
}

#[test]
fn stripes_follow_row_parity_over_placeholders_and_past_the_last_row() -> TestResult {
    // Rows 0 and 1 mounted, 2..=4 unmounted placeholders, then five empty slots.
    let mut window = Window::new(Shape::table(5, 2))?;
    assert_eq!(window.stripes()?, expected(TOP, false, 10));
    let prepared = window.counters();
    assert_eq!(prepared.preparations, 1);
    assert_eq!(prepared.boxes, 10);
    Ok(())
}

#[test]
fn a_body_scrolled_to_an_odd_first_row_starts_odd_and_continues_past_its_end() -> TestResult {
    // 13 placeholder rows and 30 points of bottom padding: at offset 80, row 3 (odd)
    // straddles the viewport top and row 13, past the end, fills the bottom.
    let mut window = Window::new(Shape {
        padding_bottom: 30.0,
        ..Shape::table(13, 0)
    })?;
    window.wheel(80.0);
    assert_eq!(window.stripes()?, expected(TOP - 8.0, true, 11));
    // An unwindowed body of the same rows, all mounted, paints the same stripes.
    let mut mounted = Window::new(Shape {
        padding_bottom: 30.0,
        windowed: false,
        ..Shape::table(13, 13)
    })?;
    mounted.wheel(80.0);
    assert_eq!(mounted.stripes()?, expected(TOP - 8.0, true, 11));
    Ok(())
}

#[test]
fn stripes_step_by_the_row_gap_of_the_body_falling_back_to_gap() -> TestResult {
    // Every stripe that starts inside the 240pt viewport is drawn: 4 at a 74pt pitch,
    // 8 at a 30pt one.
    for (gaps, pitch, count) in [
        ([Some(50.0), None, None], 74.0, 4),
        ([Some(50.0), Some(6.0), Some(40.0)], 30.0, 8),
        ([None, Some(6.0), None], 30.0, 8),
        ([Some(6.0), None, Some(40.0)], 30.0, 8),
    ] {
        let mut window = Window::new(Shape {
            gaps,
            ..Shape::table(5, 2)
        })?;
        let expected: Vec<(f32, bool)> = (0..count)
            .map(|index: u16| (TOP + f32::from(index) * pitch, index % 2 == 1))
            .collect();
        assert_eq!(window.stripes()?, expected, "{gaps:?}");
    }
    Ok(())
}

#[test]
fn a_hidden_row_takes_no_stripe_and_parity_follows_the_rows_shown() -> TestResult {
    let mut window = Window::new(Shape {
        windowed: false,
        ..Shape::table(4, 4)
    })?;
    window.commit(vec![Op::Patch {
        id: id(ROW + 1),
        props: dekto_core::PropsPatch {
            hidden: dekto_core::Patch::Set(true),
            ..dekto_core::PropsPatch::default()
        },
    }])?;
    // Rows 0, 2, 3 then seven past the end: one unbroken alternation.
    assert_eq!(window.stripes()?, expected(TOP, false, 10));
    Ok(())
}

#[test]
fn selection_fills_paint_over_stripes_and_under_rows_emphasized_or_not() -> TestResult {
    let mut window = Window::new(Shape {
        selectable: true,
        windowed: false,
        ..Shape::table(3, 3)
    })?;
    window.commit(vec![Op::Patch {
        id: id(ROW + 1),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(
                Style {
                    background: Some(RED.into()),
                    width: Some(points(10.0)),
                    ..Style::default()
                }
                .into(),
            ),
            ..dekto_core::PropsPatch::default()
        },
    }])?;
    window.click_row(1);
    let red = crate::style::color(RED);
    for (fill, other) in [(ACTIVE, INACTIVE), (INACTIVE, ACTIVE)] {
        let order: Vec<Option<Hsla>> = window
            .quads()
            .iter()
            .map(|quad| quad.background.as_solid())
            .collect();
        let stripe = order
            .iter()
            .position(|color| *color == Some(ODD))
            .ok_or("row 1's stripe")?;
        let selection = order
            .iter()
            .position(|color| *color == Some(fill))
            .ok_or("selection fill")?;
        let row = order
            .iter()
            .position(|color| *color == Some(red))
            .ok_or("row subtree")?;
        assert!(stripe < selection, "{fill:?} paints over the stripe");
        assert!(selection < row, "{fill:?} paints under the row");
        assert!(!order.contains(&Some(other)));
        // The fill covers exactly the stripe's box.
        let stripes = window.filled(ODD);
        let fills = window.filled(fill);
        assert_eq!(
            fills.first().map(|quad| quad.bounds),
            stripes.first().map(|quad| quad.bounds)
        );
        window.update(|renderer, tree| renderer.window_active(tree, false));
    }
    assert_eq!(window.stripes()?, expected(TOP, false, 10));
    Ok(())
}

#[test]
fn alternating_false_paints_none_and_a_plain_list_never_stripes() -> TestResult {
    for alternating in [Some(false), None] {
        let mut window = Window::new(Shape {
            alternating,
            ..Shape::table(5, 2)
        })?;
        window.wheel(10.0);
        window.redraw();
        assert!(window.filled(EVEN).is_empty(), "{alternating:?}");
        assert!(window.filled(ODD).is_empty(), "{alternating:?}");
        let counters = window.counters();
        assert_eq!(counters.preparations, 0);
        assert_eq!(counters.boxes, 0);
        // A registered table runs the pass and prepares nothing; no table, no pass.
        assert_eq!(counters.passes > 0, alternating.is_some());
    }
    // Turning stripes on and off again needs no other input.
    let mut window = Window::new(Shape {
        alternating: Some(false),
        ..Shape::table(5, 2)
    })?;
    let toggle = |alternating| Op::Patch {
        id: id(TABLE),
        props: dekto_core::PropsPatch {
            view: dekto_core::ViewPatch {
                table: dekto_core::Patch::Set(Table { alternating }),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..dekto_core::PropsPatch::default()
        },
    };
    window.commit(vec![toggle(true)])?;
    assert_eq!(window.stripes()?, expected(TOP, false, 10));
    window.commit(vec![toggle(false)])?;
    assert!(window.stripes()?.is_empty());
    Ok(())
}

#[test]
fn an_appearance_change_repaints_stripes_from_the_refreshed_palette() -> TestResult {
    let mut window = Window::new(Shape::table(5, 2))?;
    let (frames, prepared) = (
        window.read(|surface| surface.renderer.frames()),
        window.counters().preparations,
    );
    let (even, odd) = (
        gpui::hsla(0.3, 0.4, 0.5, 1.0),
        gpui::hsla(0.7, 0.4, 0.5, 1.0),
    );
    window.palette.set(palette(even, odd));
    // What the appearance subscription calls; GPUI keeps its test window's
    // appearance change inside its own crate at this pin.
    window.base.cx.update(|gpui_window, cx| {
        window.base.entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(gpui_window, cx);
        });
    });
    window.cx.run_until_parked();
    assert_eq!(window.read(|surface| surface.renderer.frames()), frames + 1);
    assert_eq!(window.counters().preparations, prepared + 1);
    assert!(window.filled(EVEN).is_empty());
    assert!(window.filled(ODD).is_empty());
    assert_eq!(window.stripes()?, expected(TOP, false, 10));
    Ok(())
}

#[test]
fn quiet_frames_reuse_prepared_stripes_until_scroll_or_commit_changes_them() -> TestResult {
    let mut window = Window::new(Shape::table(100, 0))?;
    let before = window.counters();
    for _ in 0..3 {
        window.redraw();
    }
    let quiet = window.counters();
    assert!(quiet.passes >= before.passes + 3);
    assert_eq!(quiet.preparations, before.preparations);
    assert_eq!(quiet.boxes, before.boxes);
    assert_eq!(window.stripes()?, expected(TOP, false, 10));
    window.wheel(24.0);
    let scrolled = window.counters();
    assert_eq!(scrolled.preparations, quiet.preparations + 1);
    assert_eq!(window.stripes()?, expected(TOP, true, 10));
    window.commit(vec![Op::Patch {
        id: id(OTHER),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(sized(1.0, 1.0).into()),
            ..dekto_core::PropsPatch::default()
        },
    }])?;
    assert_eq!(
        window.counters().preparations,
        scrolled.preparations + 1,
        "a commit invalidates once"
    );
    Ok(())
}

#[test]
fn the_palette_keeps_measured_fallbacks_and_composites_the_system_pair() -> TestResult {
    let rgb = |color: Hsla| {
        let rgba = color.to_rgb();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "converted channels lie in [0, 1]"
        )]
        [rgba.r, rgba.g, rgba.b, rgba.a].map(|channel| (channel * 255.0).round() as u8)
    };
    // TB-0's inset captures at 2x.
    let light = SelectionColors::FALLBACK.stripes;
    assert_eq!(rgb(light.even), [255, 255, 255, 255]);
    assert_eq!(rgb(light.odd), [244, 245, 245, 255]);
    let dark = SelectionColors::FALLBACK
        .with_appearance(gpui::WindowAppearance::Dark)
        .stripes;
    assert_eq!(rgb(dark.even), [30, 30, 30, 255]);
    assert_eq!(rgb(dark.odd), [41, 41, 41, 255]);
    let back = dark;
    assert_eq!(
        SelectionColors {
            stripes: back,
            ..SelectionColors::FALLBACK
        }
        .with_appearance(gpui::WindowAppearance::Light)
        .stripes,
        light
    );
    // `alternatingContentBackgroundColors` in Dark: opaque 30 and white at 4.7%,
    // which composites to the measured 41.
    let system = StripeColors::from_system(
        Some(
            gpui::Rgba {
                r: 30.0 / 255.0,
                g: 30.0 / 255.0,
                b: 30.0 / 255.0,
                a: 1.0,
            }
            .into(),
        ),
        Some(gpui::hsla(0.0, 0.0, 1.0, 0.0471)),
    )
    .ok_or("both members converted")?;
    assert_eq!(rgb(system.even), [30, 30, 30, 255]);
    assert_eq!(rgb(system.odd), [41, 41, 41, 255]);
    // Light's pair is opaque and passes through.
    let light_system = StripeColors::from_system(Some(light.even), Some(light.odd));
    assert_eq!(light_system, Some(light));
    assert_eq!(StripeColors::from_system(None, Some(light.odd)), None);
    assert_eq!(StripeColors::from_system(Some(light.even), None), None);
    Ok(())
}

#[test]
fn a_page_without_tables_records_the_same_scene_and_no_stripe_work() -> TestResult {
    let mut window = Window::new(Shape {
        alternating: None,
        windowed: false,
        selectable: true,
        ..Shape::table(3, 3)
    })?;
    window.commit(
        (0..3)
            .map(|index| Op::Patch {
                id: id(ROW + index),
                props: dekto_core::PropsPatch {
                    style: dekto_core::Patch::Set(
                        Style {
                            background: Some(RED.into()),
                            ..Style::default()
                        }
                        .into(),
                    ),
                    ..dekto_core::PropsPatch::default()
                },
            })
            .collect(),
    )?;
    window.click_row(1);
    window.redraw();
    // Window fill, the header's divider-free split, one selection fill and three
    // rows: one quad run, pinned.
    assert_eq!(
        window.read(|surface| surface.renderer.paint_op_count()),
        PaintOps { ops: 1, quads: 5 }
    );
    assert_eq!(window.filled(ACTIVE).len(), 1);
    assert_eq!(window.counters(), Counts::default());
    Ok(())
}
