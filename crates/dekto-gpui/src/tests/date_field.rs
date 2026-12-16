//! Date-mode Stepper layout and paint (DP-3) through the production element in GPUI's
//! test window: the value-independent intrinsic frame, locale digits and re-measure,
//! the selected-segment fill and ink (focused in the active window only), pending and
//! empty segments, the unchanged arrow chrome, clipping, appearance changes, and the
//! work quiet frames and non-date nodes cost.
//!
//! GPUI's test shaper gives every BMP character 0.6 em and every astral one 1.2 em, so
//! widths here follow that table; A8's sizes against real `CoreText` advances are the
//! pure-geometry test in `retained::date_field`.
use super::support::{TestWindow, logical, test_window_harness};
use super::{fixtures::*, *};
use crate::application::environment::NativeLocale;
use crate::locale::Captured;
use crate::retained::{ClippedDateRow, DateRowProbe};
use crate::selection_colors::{SelectionColors, StepperColors, TestReader};
use crate::tests::support::bounds;
use dekto_core::{
    CivilDate, DateMode, DateSegment, Edges, Locale, Overflow, PendingDigits, StepperProps,
    StepperValueRequest,
};
use gpui::{Hsla, Pixels};
use std::cell::Cell;
use std::sync::Arc;

/// Creation order is identity order: the parent, then the date leaves.
const PARENT: u64 = 65_536;

const DATE: u64 = 65_537;

const OTHER: u64 = 65_538;

const NUMERIC: u64 = 65_539;

const LIGHT: StepperColors = SelectionColors::FALLBACK.stepper;

/// One BMP character's advance at 13 pt in GPUI's test shaper.
const EM: f32 = 13.0 * 0.6;

/// A palette whose four selection backgrounds differ, so a test can tell the accent
/// fill from every grey.
fn palette() -> SelectionColors {
    SelectionColors {
        active: rgb(0x00b3_d7ff),
        inactive: rgb(0x00dc_dcdc),
        content_active: rgb(0x0029_62d9),
        content_inactive: rgb(0x00ca_caca),
        ..SelectionColors::FALLBACK
    }
}

fn rgb(hex: u32) -> Hsla {
    gpui::rgba((hex << 8) | 0xff).into()
}

fn day(year: i32, month: i32, day: i32) -> f64 {
    let epoch = dekto_core::days_from_civil(CivilDate { year, month, day }).expect("test date");
    f64::from(epoch)
}

fn date_props(value: f64, arrows: bool, style: Style) -> StepperProps {
    let mut props = StepperProps {
        date: Some(Box::new(DateMode { arrows })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        // Controlled, so a test can request values as JS does.
        value: Some(value),
        ..StepperProps::default()
    };
    *props.props.style = style;
    props
}

fn stepper(node: u64, props: StepperProps) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Stepper(Box::new(props)),
    }
}

/// A column parent with 10 pt padding that does not stretch its children.
fn padded(extra: &Style) -> Result<Op, Box<dyn Error>> {
    let edge = NonNegative::new(10.0)?;
    Ok(view(
        PARENT,
        styled(Style {
            padding: Some(Edges {
                top: edge,
                right: edge,
                bottom: edge,
                left: edge,
            }),
            align: Some(dekto_core::Align::Start),
            ..extra.clone()
        }),
    ))
}

struct Window {
    base: TestWindow,
}

test_window_harness!(Window);

impl Window {
    /// The padded parent holding `leaves` in order, in an active window whose palette
    /// is `palette()`.
    fn new(
        app: &mut TestAppContext,
        parent: &Style,
        leaves: Vec<(u64, StepperProps)>,
    ) -> Result<Self, Box<dyn Error>> {
        Self::with_palette(app, parent, leaves, &Rc::new(Cell::new(palette())))
    }

    /// As `new`, with the surface reading its colours from `colors` at every refresh.
    fn with_palette(
        app: &mut TestAppContext,
        parent: &Style,
        leaves: Vec<(u64, StepperProps)>,
        colors: &Rc<Cell<SelectionColors>>,
    ) -> Result<Self, Box<dyn Error>> {
        Self::open(app, parent, leaves, colors, true)
    }

    /// As `with_palette`, in a window activated only when `active`.
    fn open(
        app: &mut TestAppContext,
        parent: &Style,
        leaves: Vec<(u64, StepperProps)>,
        colors: &Rc<Cell<SelectionColors>>,
        active: bool,
    ) -> Result<Self, Box<dyn Error>> {
        let read = colors.clone();
        app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
        // GPUI's own opener, not `OpenActive`: this harness also opens the inactive
        // windows that tests of a background window need.
        let mut window = Self {
            base: TestWindow::open_inactive(app),
        };
        if active {
            super::activate(&mut window.cx);
        }
        let mut ops = vec![padded(parent)?];
        let ids: Vec<u64> = leaves.iter().map(|(node, _)| *node).collect();
        ops.extend(leaves.into_iter().map(|(node, props)| stepper(node, props)));
        ops.extend(ids.into_iter().map(|node| append(PARENT, node)));
        ops.push(append(0, PARENT));
        window.commit(ops)?;
        Ok(window)
    }

    /// Changes the surface directly and returns what `update` returned, then
    /// [`TestWindow::redraw`]s. Unlike [`TestWindow::update`] it does not notify the
    /// view.
    fn update<R>(&mut self, update: impl FnOnce(&mut Surface) -> R) -> R {
        let entity = self.entity.clone();
        let result = self
            .cx
            .update(|_, cx| entity.update(cx, |surface, _| update(surface)));
        self.redraw();
        result
    }

    /// Solid-filled scene quads of the latest frame in `color`, in logical points.
    fn fills(&mut self, color: Hsla) -> Vec<Bounds<Pixels>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background.as_solid() == Some(color) && quad.border_widths.top.0 == 0.0
                })
                .map(|quad| logical(quad.bounds, scale))
                .collect()
        })
    }

    /// Scene quads with a visible border: focus rings.
    fn bordered(&mut self) -> usize {
        self.cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.border_widths.top.0 > 0.0)
                .count()
        })
    }

    fn rows(&mut self) -> Vec<ClippedDateRow> {
        self.read(|surface| surface.renderer.recorded_date_rows())
    }

    fn row(&mut self) -> Result<DateRowProbe, Box<dyn Error>> {
        let rows = self.rows();
        match rows.as_slice() {
            [ClippedDateRow { row, .. }] => Ok(row.clone()),
            _ => Err(format!("one date row: {rows:?}").into()),
        }
    }

    fn segments(
        &mut self,
        node: u64,
    ) -> Option<crate::retained::date_field::PerSegment<Bounds<Pixels>>> {
        self.read(|surface| surface.renderer.date_segments(id(node)))
    }

    fn set_value(&mut self, node: u64, value: f64) -> TestResult {
        let revision = self
            .read_with(|surface, cx| {
                surface
                    .tree(cx)
                    .stepper_state(id(node))
                    .map(dekto_core::StepperState::revision)
            })
            .ok_or("a stepper")?;
        self.commit(vec![Op::SetStepperValue(Box::new(
            StepperValueRequest::new(id(node), revision, value)?,
        ))])?;
        Ok(())
    }

    /// Gives the surface an environment whose locale is en-US until a publish.
    fn install_locale(&mut self) -> TestResult {
        self.base.cx.update(|gpui_window, cx| {
            self.base.entity.update(cx, |surface, cx| {
                surface.install_environment(
                    gpui_window,
                    cx,
                    Rc::new(|_| {}),
                    Rc::new(|_| unreachable!("valid native sample")),
                    crate::Titlebar::Standard,
                    NativeLocale::fixed(Captured::en_us()),
                )
            })
        })?;
        Ok(())
    }

    /// Publishes `locale` as a change of the system's, after [`Self::install_locale`].
    fn publish_locale(&mut self, locale: &Arc<Locale>) {
        let captured = Captured {
            locale: Arc::clone(locale),
            fallback: None,
        };
        self.base.cx.update(|_, cx| {
            self.base
                .entity
                .update(cx, |surface, cx| surface.locale_changed(captured, cx));
        });
        self.cx.run_until_parked();
    }

    fn cursor(&mut self, segment: DateSegment, pending: Option<PendingDigits>) -> TestResult {
        if self.update(|surface| {
            surface
                .renderer
                .set_date_cursor(id(DATE), Some(segment), pending)
        }) {
            Ok(())
        } else {
            Err("a date leaf".into())
        }
    }
}

/// Whether two logical lengths agree to well under a device pixel.
fn near(left: Pixels, right: f32) -> bool {
    (f32::from(left) - right).abs() < 1e-3
}

fn uniform(row: &DateRowProbe) -> Option<Hsla> {
    match row.runs.as_slice() {
        [(range, color)] if *range == (0..row.text.len()) => Some(*color),
        _ => None,
    }
}

#[test]
fn the_intrinsic_frame_is_the_widest_text_and_never_follows_the_value() -> TestResult {
    let mut app = TestAppContext::single();
    let small = Style {
        font_size: Some(NonNegative::new(11.0)?),
        ..Style::default()
    };
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![
            (DATE, date_props(day(2026, 1, 1), true, Style::default())),
            (OTHER, date_props(day(2026, 1, 1), false, Style::default())),
            (NUMERIC, date_props(day(2026, 1, 1), true, small)),
        ],
    )?;
    // "44/44/4444" at 13 pt: ten characters and the field-only insets, 2.5 pt left
    // and 3 pt right (C3-2); with arrows the right inset gives way to the 6.25 pt gap, the
    // 13 pt face and its 3.5 pt margin (103.25 → 103 on the 2x grid).
    let field = 10.0 * EM + 5.5;
    let with_arrows = 103.0;
    assert!(near(px(10.0 * EM + 2.5 + 22.75), 103.25));
    assert_eq!(
        window.painted(DATE),
        Some(bounds(10.0, 10.0, with_arrows, 26.0))
    );
    // Without arrows: the field alone, its line box rounded up plus 5.
    assert_eq!(window.painted(OTHER), Some(bounds(10.0, 36.0, field, 21.0)));
    // 11 pt takes the small arrow column (C3-1): a 5.21 pt gap, a 13 pt face and a 2 pt
    // margin (88.71 → 88.5 at 2x); it is 22 tall.
    let small_width = 10.0 * 11.0 * 0.6 + 2.5 + 5.21 + 15.0;
    let Some(small) = window.painted(NUMERIC) else {
        return Err("small leaf painted".into());
    };
    assert!(
        (f32::from(small.size.width) - small_width).abs() <= 0.25,
        "{small:?}"
    );
    assert!(near(small.size.height, 22.0), "{small:?}");
    assert_eq!(window.row_count(), 3);
    let before = window.counters();
    window.set_value(DATE, day(2026, 12, 31))?;
    let work = window.counters() - before;
    assert_eq!(
        window.painted(DATE),
        Some(bounds(10.0, 10.0, with_arrows, 26.0))
    );
    // A value change touches no style or layout and reshapes one line.
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.shapes, 1);
    let rows = window.rows();
    assert!(
        rows.iter()
            .any(|recorded| recorded.row.text == "12/31/2026"),
        "{rows:?}"
    );
    Ok(())
}

impl Window {
    fn row_count(&mut self) -> usize {
        self.rows().len()
    }
}

#[test]
fn a_locale_change_remeasures_date_leaves_only_and_once() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![
            (DATE, date_props(day(2026, 11, 15), true, Style::default())),
            (
                OTHER,
                date_props(day(2026, 11, 15), false, Style::default()),
            ),
            (NUMERIC, StepperProps::default()),
        ],
    )?;
    window.install_locale()?;
    window.redraw();
    assert_eq!(
        window.read(|surface| surface.renderer.date_locale_revision()),
        0
    );
    let width = window.painted(DATE).map(|bounds| bounds.size.width);
    // Digit 7 is an astral character, twice as wide as the rest in the test shaper:
    // every digit position takes it, and the digits paint through the table.
    let mut wide = Locale::en_us();
    wide.tag = "x-wide".into();
    wide.digits = ["0", "1", "2", "3", "4", "5", "6", "\u{1d7d5}", "8", "9"].map(Box::from);
    wide.validate()?;
    let wide = Arc::new(wide);
    let before = window.counters();
    window.publish_locale(&wide);
    let work = window.counters() - before;
    assert_eq!(
        window.read(|surface| surface.renderer.date_locale_revision()),
        1
    );
    // The two date leaves restyle; the numeric Stepper and the parent do not.
    assert_eq!(work.styled, 2);
    // One font: ten digit probes and one widest line, then each field's own line.
    assert_eq!(work.shapes, 11 + 2);
    // 165.65 and 145.9 round to the 0.5 pt device grid.
    let text = 8.0 * 2.0 * EM + 2.0 * EM;
    assert!(near(px(text + 5.5), 145.9));
    assert!(near(px(text + 2.5 + 22.75), 165.65));
    assert_eq!(window.painted(DATE), Some(bounds(10.0, 10.0, 165.5, 26.0)));
    assert_eq!(window.painted(OTHER), Some(bounds(10.0, 36.0, 146.0, 21.0)));
    assert_ne!(window.painted(DATE).map(|bounds| bounds.size.width), width);
    assert_eq!(
        window.painted(NUMERIC),
        Some(bounds(10.0, 57.0, 20.0, 26.0))
    );
    let rows = window.rows();
    assert!(
        rows.iter()
            .all(|recorded| recorded.row.text == "11/15/2026"),
        "no 7 in the value: {rows:?}"
    );
    window.set_value(DATE, day(2027, 7, 17))?;
    let rows = window.rows();
    assert!(
        rows.iter()
            .any(|recorded| recorded.row.text == "\u{1d7d5}/1\u{1d7d5}/202\u{1d7d5}"),
        "{rows:?}"
    );
    // A time-zone republish carries an equal locale: nothing re-measures or reshapes.
    let before = window.counters();
    window.publish_locale(&Arc::new((*wide).clone()));
    let work = window.counters() - before;
    assert_eq!(
        window.read(|surface| surface.renderer.date_locale_revision()),
        1
    );
    assert_eq!(work.styled, 0);
    assert_eq!(work.shapes, 0);
    Ok(())
}

#[test]
fn the_selected_segment_fills_only_while_focused_in_the_active_window() -> TestResult {
    let mut app = TestAppContext::single();
    let colors = palette();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
    )?;
    // Unfocused: one label-ink run, no fill.
    assert_eq!(uniform(&window.row()?), Some(LIGHT.ink));
    assert!(window.fills(colors.content_active).is_empty());
    window.key("tab");
    let row = window.row()?;
    assert_eq!(row.text, "11/15/2026");
    // The first segment in pattern order (the month) is selected: white ink on it.
    assert_eq!(
        row.runs,
        [(0..2, colors.alternate_selected_text), (2..10, LIGHT.ink),]
    );
    let Some(segments) = window.segments(DATE) else {
        return Err("segment rects".into());
    };
    assert_eq!(window.fills(colors.content_active), [segments.month]);
    // The fill covers the month's two-digit slot plus 1 pt each side (N2).
    assert!(near(segments.month.origin.x, 12.5 - 1.0), "{segments:?}");
    // 2 × 7.8 + 2 = 17.6, its right edge snapped to the 0.5 pt device grid.
    assert!(near(segments.month.size.width, 17.5), "{segments:?}");
    // 16 pt at 13 pt, centred on the line box to the 0.5 pt device grid.
    assert!(near(segments.month.size.height, 16.0), "{segments:?}");
    let line_middle = row.origin.y + row.line_height / 2.0;
    assert!(
        (f32::from(segments.month.center().y - line_middle)).abs() <= 0.5,
        "{segments:?} {row:?}"
    );
    assert!(segments.month.right() < segments.day.origin.x);
    assert!(segments.day.right() < segments.year.origin.x);
    // No whole-field ring: the selected segment is the focus indicator (A7). The one
    // bordered quad is the text area's bezel (N3).
    assert_eq!(window.bordered(), 1);
    window.cx.deactivate_window();
    window.redraw();
    // Inactive: no fill at all, in no grey either, and plain ink.
    for color in [
        colors.content_active,
        colors.content_inactive,
        colors.active,
        colors.inactive,
    ] {
        assert!(window.fills(color).is_empty(), "{color:?}");
    }
    assert_eq!(uniform(&window.row()?), Some(LIGHT.ink));
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.redraw();
    assert_eq!(window.fills(colors.content_active), [segments.month]);
    Ok(())
}

#[test]
fn pending_digits_paint_raw_and_an_empty_buffer_paints_a_blank_selected_segment() -> TestResult {
    let mut app = TestAppContext::single();
    let colors = palette();
    let value = day(2026, 11, 15);
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(value, true, Style::default()))],
    )?;
    window.key("tab");
    #[expect(clippy::cast_possible_truncation, reason = "a civil epoch day")]
    let epoch = value as i32;
    // One typed 1 in the month: unpadded, white, selected.
    let mut typed = PendingDigits::new(epoch, DateSegment::Month)?;
    typed.push(1);
    window.cursor(DateSegment::Month, Some(typed))?;
    let row = window.row()?;
    assert_eq!(row.text, "1/15/2026");
    assert_eq!(
        row.runs,
        [(0..1, colors.alternate_selected_text), (1..9, LIGHT.ink)]
    );
    // A typed leading zero shows as typed.
    let mut zero = PendingDigits::new(epoch, DateSegment::Day)?;
    zero.push(0);
    window.cursor(DateSegment::Day, Some(zero))?;
    assert_eq!(window.row()?.text, "11/0/2026");
    // An empty buffer keeps the committed text's place but paints it blank, selected.
    let empty = PendingDigits::new(epoch, DateSegment::Day)?;
    window.cursor(DateSegment::Day, Some(empty))?;
    let row = window.row()?;
    assert_eq!(row.text, "11/15/2026");
    assert_eq!(
        row.runs,
        [
            (0..3, LIGHT.ink),
            (3..5, Hsla::transparent_black()),
            (5..10, LIGHT.ink),
        ]
    );
    let Some(segments) = window.segments(DATE) else {
        return Err("segment rects".into());
    };
    assert!(segments.day.size.width > px(0.0));
    assert_eq!(window.fills(colors.content_active), [segments.day]);
    // The stored value never changed.
    let stored = window.read_with(|surface, cx| {
        surface
            .tree(cx)
            .stepper_state(id(DATE))
            .map(dekto_core::StepperState::value)
    });
    assert_eq!(stored, Some(value));
    Ok(())
}

#[test]
fn arrows_draw_the_stepper_chrome_on_the_arrow_face_and_only_with_arrows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
    )?;
    let Some(leaf) = window.painted(DATE) else {
        return Err("painted".into());
    };
    // N4: a 13 × 20 face centred in the 26 pt leaf, 3.5 pt in from its right edge.
    let face = bounds(f32::from(leaf.right()) - 16.5, 13.0, 13.0, 20.0);
    assert_eq!(window.fills(LIGHT.face), [face]);
    let paths = window.paths();
    let [
        RecordedPath {
            bounds: chevrons,
            clip,
            color: ink,
        },
    ] = paths.as_slice()
    else {
        return Err(format!("one chevron path: {paths:?}").into());
    };
    assert_eq!(*ink, LIGHT.ink);
    // Both 7.5 × 4.5 pt chevrons in one path: 7.5 wide, each about 4.5 tall.
    assert!(near(chevrons.size.width, 7.5), "{chevrons:?}");
    assert!(
        (f32::from(chevrons.size.height) - (10.0 + 4.5)).abs() <= 0.5,
        "{chevrons:?}"
    );
    assert!(face.contains(&chevrons.center()), "{chevrons:?}");
    assert!(clip.contains(&face.origin));
    // The pointer's arrows are N4's hit area: from 3.5 pt left of the face to the
    // leaf's right edge, full height, split at the face's middle.
    let geometry = window.read_with(|surface, cx| {
        surface
            .renderer
            .stepper_geometry(surface.tree(cx), id(DATE))
    });
    let hit = bounds(
        f32::from(face.origin.x) - 3.5,
        10.0,
        20.0,
        f32::from(leaf.size.height),
    );
    assert_eq!(geometry, Some((hit, face.center().y)));
    window.commit(vec![
        Op::Remove {
            parent: id(PARENT),
            child: id(DATE),
        },
        Op::Destroy { id: id(DATE) },
        stepper(
            OTHER,
            date_props(day(2026, 11, 15), false, Style::default()),
        ),
        append(PARENT, OTHER),
    ])?;
    assert!(window.fills(LIGHT.face).is_empty());
    assert!(window.paths().is_empty());
    assert_eq!(window.row()?.text, "11/15/2026");
    let geometry = window.read_with(|surface, cx| {
        surface
            .renderer
            .stepper_geometry(surface.tree(cx), id(OTHER))
    });
    assert!(geometry.is_none());
    // The destroyed leaf's state went with it.
    assert_eq!(window.read(|surface| surface.renderer.date_leaves()), 1);
    Ok(())
}

#[test]
fn the_small_size_draws_appkits_13_by_16_face_and_full_size_chevrons() -> TestResult {
    let mut app = TestAppContext::single();
    let small = Style {
        font_size: Some(NonNegative::new(11.0)?),
        ..Style::default()
    };
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, small))],
    )?;
    let Some(leaf) = window.painted(DATE) else {
        return Err("painted".into());
    };
    // C3-1: a 13 × 16 face centred in the 22 pt leaf, 2 pt in from its right edge, not
    // the regular face scaled by 11/13 (11 × 16.9).
    assert!(near(leaf.size.height, 22.0), "{leaf:?}");
    let face = bounds(f32::from(leaf.right()) - 15.0, 13.0, 13.0, 16.0);
    assert_eq!(window.fills(LIGHT.face), [face]);
    let paths = window.paths();
    let [
        RecordedPath {
            bounds: chevrons, ..
        },
    ] = paths.as_slice()
    else {
        return Err(format!("one chevron path: {paths:?}").into());
    };
    // The chevrons stay 7.5 pt wide, as the regular size's.
    assert!(near(chevrons.size.width, 7.5), "{chevrons:?}");
    assert!(face.contains(&chevrons.center()), "{chevrons:?}");
    // The hit area is the small `NSStepper`'s 17 pt frame: 2 pt left of the face.
    let geometry = window.read_with(|surface, cx| {
        surface
            .renderer
            .stepper_geometry(surface.tree(cx), id(DATE))
    });
    let hit = bounds(f32::from(face.origin.x) - 2.0, 10.0, 17.0, 22.0);
    assert_eq!(geometry, Some((hit, face.center().y)));
    // C4-3: the bezel runs the leaf's full 22 pt, 3 pt above and below the face, with
    // the regular size's 6.5 pt corner; it still stops at the 20.21 pt arrow column,
    // snapped to the 2x grid.
    let quads = window.bezel_quads();
    let [(bezel, _, _, radius)] = quads.as_slice() else {
        return Err(format!("one bezel: {quads:?}").into());
    };
    let column_left = f32::from(leaf.right()) - (5.21 + 13.0 + 2.0);
    assert_eq!(bezel.origin, leaf.origin);
    assert_eq!(bezel.size.height, px(22.0));
    assert!(
        (f32::from(bezel.right()) - column_left).abs() <= 0.25,
        "{bezel:?}"
    );
    assert_eq!(*radius, px(6.5));
    Ok(())
}

#[test]
fn the_field_only_text_sits_half_a_point_right_and_a_point_higher() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![
            (DATE, date_props(day(2026, 11, 15), true, Style::default())),
            (
                OTHER,
                date_props(day(2026, 11, 15), false, Style::default()),
            ),
        ],
    )?;
    let rows = window.rows();
    let [
        ClippedDateRow { row: arrowed, .. },
        ClippedDateRow { row: field, .. },
    ] = rows.as_slice()
    else {
        return Err(format!("two date rows: {rows:?}").into());
    };
    // With arrows: 2.5 pt in (hue-10), the 15.5 pt line box centred in the 26 pt leaf
    // (10 + 5.25 → 15.0 on the 2x grid).
    assert_eq!(arrowed.origin, point(px(12.5), px(15.0)));
    // Without (C3-2): 2.5 pt in, and 1 pt above centre, so the digits' ink centres in
    // the frame as `AppKit`'s does (36 + 2.75 - 1 → 37.5).
    assert_eq!(field.line_height, px(15.5));
    assert_eq!(field.origin, point(px(12.5), px(37.5)));
    Ok(())
}

#[test]
fn a_window_opened_inactive_draws_grey_chevrons_until_its_first_activation() -> TestResult {
    let mut app = TestAppContext::single();
    // A test window opens inactive, as a window shown behind another app does.
    let mut window = Window::open(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
        &Rc::new(Cell::new(palette())),
        false,
    )?;
    let inks = |window: &mut Window| -> Vec<Hsla> {
        window.paths().into_iter().map(|path| path.color).collect()
    };
    assert_eq!(inks(&mut window), [LIGHT.inactive_ink]);
    super::activate(&mut window.cx);
    assert_eq!(inks(&mut window), [LIGHT.ink]);
    Ok(())
}

/// A regression guard rather than proof of the fix: the test platform opens every
/// window inactive, so a surface built while its window is already key is reached by
/// replacing the root of a window activated first. No activation change follows it.
#[test]
fn a_surface_built_in_an_active_window_draws_active_chevrons_at_once() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, &Style::default(), Vec::new())?;
    window.entity = window.cx.update(|gpui_window, cx| {
        gpui_window.replace_root(cx, |gpui_window, cx| {
            surface(Rc::new(|_| {}), gpui_window, cx)
        })
    });
    window.commit(vec![
        padded(&Style::default())?,
        stepper(DATE, date_props(day(2026, 11, 15), true, Style::default())),
        append(PARENT, DATE),
        append(0, PARENT),
    ])?;
    let inks: Vec<Hsla> = window.paths().into_iter().map(|path| path.color).collect();
    assert_eq!(inks, [LIGHT.ink]);
    Ok(())
}

#[test]
fn chevrons_grey_while_the_window_is_inactive_and_return_on_activation() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
    )?;
    let inks = |window: &mut Window| -> Vec<Hsla> {
        window.paths().into_iter().map(|path| path.color).collect()
    };
    assert_eq!(inks(&mut window), [LIGHT.ink]);
    let before = window.counters();
    // C3-3: activation alone repaints them, with no commit, restyle or reshape.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [LIGHT.inactive_ink]);
    assert_eq!(LIGHT.inactive_ink, grey(118.0));
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [LIGHT.ink]);
    let work = window.counters() - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.shapes, 0);
    Ok(())
}

#[test]
fn dark_chevrons_take_161_while_the_window_is_inactive() -> TestResult {
    let mut app = TestAppContext::single();
    let dark = palette().with_appearance(gpui::WindowAppearance::Dark);
    let mut window = Window::with_palette(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
        &Rc::new(Cell::new(dark)),
    )?;
    let inks = |window: &mut Window| -> Vec<Hsla> {
        window.paths().into_iter().map(|path| path.color).collect()
    };
    assert_eq!(inks(&mut window), [grey(223.0)]);
    // CUA-4 C4-1: the first-responder `NSDatePicker` goes 224 → 161 on screen.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [grey(161.0)]);
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [grey(223.0)]);
    Ok(())
}

#[test]
fn text_and_fill_clip_to_the_leaf_inside_the_clip_in_effect() -> TestResult {
    let mut app = TestAppContext::single();
    let colors = palette();
    // The parent clips to its 50 pt width less 10 pt padding each side.
    let mut window = Window::new(
        &mut app,
        &Style {
            width: Some(points(50.0)),
            overflow: Some(Overflow::Hidden),
            ..Style::default()
        },
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
    )?;
    window.key("tab");
    let rows = window.rows();
    let [ClippedDateRow { clip, .. }] = rows.as_slice() else {
        return Err(format!("one row: {rows:?}").into());
    };
    // The parent's padding box ends at 50.
    assert_eq!(*clip, bounds(10.0, 10.0, 40.0, 26.0));
    // The arrow face is outside the clip and records nothing.
    assert!(window.fills(LIGHT.face).is_empty());
    assert_eq!(window.fills(colors.content_active).len(), 1);
    // A leaf scrolled wholly outside the clip records no row.
    window.commit(vec![Op::Patch {
        id: id(DATE),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(
                Style {
                    margin: Some(super::support::margins([
                        dekto_core::Finite::new(0.0)?,
                        dekto_core::Finite::new(0.0)?,
                        dekto_core::Finite::new(0.0)?,
                        dekto_core::Finite::new(60.0)?,
                    ])),
                    ..Style::default()
                }
                .into(),
            ),
            ..dekto_core::PropsPatch::default()
        },
    }])?;
    assert!(window.rows().is_empty());
    assert!(window.fills(colors.content_active).is_empty());
    Ok(())
}

#[test]
fn an_appearance_switch_recolours_ink_and_arrows_without_reshaping() -> TestResult {
    let mut app = TestAppContext::single();
    let current = Rc::new(Cell::new(palette()));
    let mut window = Window::with_palette(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
        &current,
    )?;
    assert_eq!(uniform(&window.row()?), Some(LIGHT.ink));
    let dark = palette().with_appearance(gpui::WindowAppearance::Dark);
    assert_ne!(dark.stepper.ink, LIGHT.ink);
    current.set(dark);
    let before = window.counters();
    window.base.cx.update(|gpui_window, cx| {
        window.base.entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(gpui_window, cx);
        });
    });
    window.cx.run_until_parked();
    let work = window.counters() - before;
    assert_eq!(uniform(&window.row()?), Some(dark.stepper.ink));
    assert_eq!(window.fills(dark.stepper.face).len(), 1);
    assert_eq!(work.shapes, 0);
    assert_eq!(work.styled, 0);
    Ok(())
}

impl Window {
    /// Bordered scene quads of the latest frame as (bounds, fill, border colour), in
    /// logical points.
    fn bezels(&mut self) -> Vec<(Bounds<Pixels>, Option<Hsla>, Hsla)> {
        self.bezel_quads()
            .into_iter()
            .map(|(bounds, fill, border, _)| (bounds, fill, border))
            .collect()
    }

    /// `bezels` with each quad's top-left corner radius, in logical points.
    fn bezel_quads(&mut self) -> Vec<(Bounds<Pixels>, Option<Hsla>, Hsla, Pixels)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.border_widths.top.0 > 0.0)
                .map(|quad| {
                    (
                        logical(quad.bounds, scale),
                        quad.background.as_solid(),
                        quad.border_color,
                        px(quad.corner_radii.top_left.0 / scale),
                    )
                })
                .collect()
        })
    }
}

fn grey(level: f32) -> Hsla {
    Hsla {
        h: 0.0,
        s: 0.0,
        l: level / 255.0,
        a: 1.0,
    }
}

#[test]
fn a_bezel_backs_the_text_area_in_light_and_dark() -> TestResult {
    let mut app = TestAppContext::single();
    let current = Rc::new(Cell::new(palette()));
    let mut window = Window::with_palette(
        &mut app,
        &Style::default(),
        vec![
            (DATE, date_props(day(2026, 11, 15), true, Style::default())),
            (
                OTHER,
                date_props(day(2026, 11, 15), false, Style::default()),
            ),
        ],
        &current,
    )?;
    let (Some(with_arrows), Some(field)) = (window.painted(DATE), window.painted(OTHER)) else {
        return Err("painted".into());
    };
    // With arrows: the leaf less the 22.75 pt arrow column, 1 pt off top and bottom,
    // so the face stays outside it, with a 6.5 pt corner (CUA-4 C4-2: `AppKit`'s fit
    // 6.25, which reads Dekto's corners 0.25 low). Without: the field grown by 1 pt on every side,
    // as `AppKit` draws an 81 × 23 bezel for a 79 × 21 frame (C3-2), with a 6 pt
    // corner; the leaf's own frame, which layout and hits use, is unchanged.
    // The bezel's right edge snaps to the 0.5 pt grid as layout rounds: 103 − 22.75
    // = 80.25 → 80.
    assert!(near(with_arrows.size.width, 103.0), "{with_arrows:?}");
    assert_eq!(field, bounds(10.0, 36.0, 10.0 * EM + 5.5, 21.0));
    let arrowed = bounds(10.0, 11.0, 80.0, 24.0);
    let drawn = field.dilate(px(1.0));
    assert_eq!(
        window.bezel_quads(),
        [
            (arrowed, Some(grey(255.0)), grey(243.0), px(6.5)),
            (drawn, Some(grey(255.0)), grey(243.0), px(6.0)),
        ]
    );
    // Dark: a dark fill under the light ink (CUA-2: ink 223 on white was 1.3:1).
    current.set(palette().with_appearance(gpui::WindowAppearance::Dark));
    window.base.cx.update(|gpui_window, cx| {
        window.base.entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(gpui_window, cx);
        });
    });
    window.cx.run_until_parked();
    let dark = [
        (arrowed, Some(grey(30.0)), grey(40.0)),
        (drawn, Some(grey(30.0)), grey(40.0)),
    ];
    assert_eq!(window.bezels(), dark);
    // A disabled field keeps its bezel; its ink and face dim instead.
    let mut disabled = date_props(day(2026, 11, 15), true, Style::default());
    disabled.disabled = true;
    let mut window = Window::new(&mut app, &Style::default(), vec![(DATE, disabled)])?;
    assert_eq!(window.bezels(), [(arrowed, Some(grey(255.0)), grey(243.0))]);
    Ok(())
}

#[test]
fn a_narrow_value_and_a_pending_digit_fill_their_whole_slot() -> TestResult {
    let mut app = TestAppContext::single();
    let colors = palette();
    // "1/5/2026": one-digit month and day, each in a two-digit slot (N1).
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 1, 5), true, Style::default()))],
    )?;
    window.key("tab");
    assert_eq!(window.row()?.text, "1/5/2026");
    let Some(segments) = window.segments(DATE) else {
        return Err("segment rects".into());
    };
    // 2 × 7.8 + 2 = 17.6 on the 0.5 pt grid, for one glyph as for two (N2).
    assert!(near(segments.month.size.width, 17.5), "{segments:?}");
    assert!(near(segments.day.size.width, 17.5), "{segments:?}");
    assert_eq!(window.fills(colors.content_active), [segments.month]);
    // The slots never move with the value: the day's slot starts where a
    // two-digit month's would end, plus the slash.
    let day_left = 12.5 + 2.0 * EM + EM - 1.0;
    assert!(
        (f32::from(segments.day.origin.x) - day_left).abs() <= 0.25,
        "{segments:?}"
    );
    // The glyphs paint right-aligned in their slots: the one-digit month and day
    // each move right by one test-shaper digit from their shaped place, the year by
    // none; the slash after the month sits at the month slot's end.
    let row = window.row()?;
    // Where the glyph `position` characters in paints unshifted.
    let shaped = |position: f32| 12.5 + EM * position;
    // Whether glyph `index` of `row` paints at `x`, to well under a device pixel.
    let painted = |row: &DateRowProbe, index: usize, x: f32| {
        row.glyphs
            .iter()
            .find(|(glyph, _)| *glyph == index)
            .is_some_and(|(_, painted)| near(*painted, x))
    };
    assert!(painted(&row, 0, shaped(0.0) + EM), "month {row:?}");
    assert!(painted(&row, 1, shaped(1.0) + EM), "slash {row:?}");
    assert!(painted(&row, 2, shaped(2.0) + 2.0 * EM), "day {row:?}");
    assert!(painted(&row, 4, shaped(4.0) + 2.0 * EM), "year {row:?}");
    // A pending digit keeps the full slot's fill.
    let epoch = dekto_core::days_from_civil(CivilDate {
        year: 2026,
        month: 1,
        day: 5,
    })?;
    let mut typed = PendingDigits::new(epoch, DateSegment::Day)?;
    typed.push(1);
    window.cursor(DateSegment::Day, Some(typed))?;
    // The typed "1" right-aligns in the day's slot, as "5" did.
    let row = window.row()?;
    assert_eq!(row.text, "1/1/2026");
    assert!(painted(&row, 2, shaped(2.0) + 2.0 * EM), "pending {row:?}");
    assert_eq!(window.fills(colors.content_active), [segments.day]);
    Ok(())
}

/// desk-22: "17/11/2026" read as "17/ 11/2026", because the proportional `1` left a full
/// two-digit month narrower than its slot. The `1` of this test's system face is half as
/// wide as its other digits until the font asks for tabular ones.
#[test]
fn two_digit_fields_leave_no_space_after_a_separator_in_any_field_order() -> TestResult {
    let mut app = super::support::faces::app();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 17), true, Style::default()))],
    )?;
    window.install_locale()?;
    for (pattern, text) in [
        ("M/d/y", "11/17/2026"),
        ("d/M/y", "17/11/2026"),
        ("dd.MM.y", "17.11.2026"),
        ("dd-MM-y", "17-11-2026"),
        ("y-MM-dd", "2026-11-17"),
        ("y/M/d", "2026/11/17"),
        ("y. M. d.", "2026. 11. 17."),
    ] {
        let mut locale = Locale::en_us();
        locale.date_pattern = pattern.into();
        locale.validate()?;
        window.publish_locale(&Arc::new(locale));
        let row = window.row()?;
        assert_eq!(row.text, text);
        // Every character of this face but the proportional `1` is 0.6 em.
        for (index, painted) in &row.glyphs {
            let x = 12.5 + EM * f32::from(u16::try_from(*index)?);
            assert!(near(*painted, x), "{text}: {painted} for glyph {index}");
        }
    }
    Ok(())
}

#[test]
fn a_quiet_frame_reshapes_nothing_and_selection_moves_only_recolour() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
    )?;
    window.key("tab");
    let records = window.read(|surface| surface.renderer.date_records());
    let before = window.counters();
    window.redraw();
    window.redraw();
    let work = window.counters() - before;
    assert!(window.read(|surface| surface.renderer.date_records()) > records);
    assert_eq!(work.shapes, 0);
    assert_eq!(work.styled, 0);
    assert_eq!(work.measures, 0);
    let before = window.counters();
    window.cursor(DateSegment::Year, None)?;
    let work = window.counters() - before;
    assert_eq!(work.shapes, 0);
    assert_eq!(window.row()?.runs.len(), 2);
    Ok(())
}

#[test]
fn non_date_nodes_do_no_date_work() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(NUMERIC, StepperProps::default())],
    )?;
    let mut ops = Vec::new();
    for index in 0..1_000 {
        let node = 70_000 + index;
        ops.push(view(node, styled(sized(4.0, 4.0))));
        ops.push(append(PARENT, node));
    }
    window.commit(ops)?;
    window.key("tab");
    window.redraw();
    assert_eq!(window.read(|surface| surface.renderer.date_records()), 0);
    assert_eq!(window.read(|surface| surface.renderer.date_leaves()), 0);
    assert!(window.rows().is_empty());
    // The numeric Stepper keeps its full-frame face and its ring.
    assert_eq!(window.fills(LIGHT.face), [bounds(10.0, 10.0, 20.0, 26.0)]);
    assert!(window.bordered() > 0);
    Ok(())
}

fn arrows_patch(arrows: bool) -> Op {
    Op::Patch {
        id: id(DATE),
        props: dekto_core::PropsPatch {
            slider: Some(Box::new(dekto_core::SliderPatch {
                stepper: Some(Box::new(dekto_core::StepperPatch {
                    date: dekto_core::Patch::Set(Box::new(DateMode { arrows })),
                    ..dekto_core::StepperPatch::default()
                })),
                ..dekto_core::SliderPatch::default()
            })),
            ..dekto_core::PropsPatch::default()
        },
    }
}

#[test]
fn patching_arrows_on_a_mounted_field_resizes_and_repaints_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(day(2026, 11, 15), true, Style::default()))],
    )?;
    let field = 10.0 * EM + 5.5;
    assert_eq!(window.fills(LIGHT.face).len(), 1);
    window.commit(vec![arrows_patch(false)])?;
    assert_eq!(window.painted(DATE), Some(bounds(10.0, 10.0, field, 21.0)));
    assert!(window.fills(LIGHT.face).is_empty());
    assert!(window.paths().is_empty());
    let geometry = window.read_with(|surface, cx| {
        surface
            .renderer
            .stepper_geometry(surface.tree(cx), id(DATE))
    });
    assert!(geometry.is_none());
    window.commit(vec![arrows_patch(true)])?;
    assert_eq!(window.painted(DATE), Some(bounds(10.0, 10.0, 103.0, 26.0)));
    assert_eq!(window.fills(LIGHT.face).len(), 1);
    Ok(())
}

#[test]
fn declared_colour_and_disabled_ink_replace_the_label_ink() -> TestResult {
    let mut app = TestAppContext::single();
    let red = dekto_core::Color {
        r: 200,
        g: 0,
        b: 0,
        a: 255,
    };
    let mut disabled = date_props(day(2026, 11, 15), true, Style::default());
    disabled.disabled = true;
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![
            (
                DATE,
                date_props(
                    day(2026, 11, 15),
                    true,
                    Style {
                        color: Some(red.into()),
                        ..Style::default()
                    },
                ),
            ),
            (OTHER, disabled),
        ],
    )?;
    let rows = window.rows();
    let inks: Vec<_> = rows.iter().map(|recorded| uniform(&recorded.row)).collect();
    assert_eq!(
        inks,
        [Some(crate::style::color(red)), Some(LIGHT.disabled_ink)]
    );
    Ok(())
}

#[test]
fn only_a_press_on_the_arrow_face_steps_the_value() -> TestResult {
    let mut app = TestAppContext::single();
    let value = day(2026, 11, 15);
    let mut window = Window::new(
        &mut app,
        &Style::default(),
        vec![(DATE, date_props(value, true, Style::default()))],
    )?;
    let stored = |window: &mut Window| {
        window.read_with(|surface, cx| {
            surface
                .tree(cx)
                .stepper_state(id(DATE))
                .map(dekto_core::StepperState::value)
        })
    };
    let press = |window: &mut Window, x: f32, y: f32| {
        let at = point(px(x), px(y));
        window
            .cx
            .simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::default());
        window
            .cx
            .simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::default());
    };
    // On the text: no step (DP-4 gives it a segment meaning).
    press(&mut window, 20.0, 23.0);
    assert_eq!(stored(&mut window), Some(value));
    // On the face's upper half: one step up of the selected segment (DP-4), the
    // month, which the press on the text selected.
    let Some(leaf) = window.painted(DATE) else {
        return Err("painted".into());
    };
    press(&mut window, f32::from(leaf.right()) - 6.5, 14.0);
    assert_eq!(stored(&mut window), Some(day(2026, 12, 15)));
    Ok(())
}
