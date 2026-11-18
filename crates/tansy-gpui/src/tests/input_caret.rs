//! CARET-1: an editable `TextInput`'s caret paints in the palette's insertion point colour
//! (`NSColor.textInsertionPointColor`, the accent) whatever colour its text declares, and
//! blinks natively with `AppKit`'s measured phases while its window is key and its
//! selection is empty. An edit, caret move, input-method update, focus gain or regaining
//! key shows it solid and restarts the phase; a blink wake only repaints. A read-only
//! input keeps its steady value-ink caret, and without a blinking caret nothing wakes.
//!
//! CARET-1b: the user's blink periods set the phases, "Prefer non-blinking text insertion
//! indicator" keeps the caret steady with no timer, and a non-empty selection hides an
//! editable input's caret as `AppKit` hides its insertion point. Settings come from an
//! injected reader; no test reads the user's real defaults.
use super::{fixtures::*, *};
use crate::retained::{BlinkPeriods, CaretSettings};
use crate::selection_colors::{
    INSERTION_POINT, SelectionColors, TestCaretReader, TestReader, TextInks,
};
use gpui::{Entity, Hsla};
use std::cell::Cell;
use std::time::Duration;
use tansy_core::{Accessibility, AccessibilityState, Color, TextInputProps};

const INPUT: u64 = 65600;
const MULTILINE: u64 = 65601;
const READ_ONLY: u64 = 65602;
const RED_INPUT: u64 = 65603;
const DISABLED: u64 = 65604;
const TALL: u64 = 65605;

/// An accent other than the default blue, as System Settings would resolve it.
const PURPLE: Hsla = Hsla {
    h: 0.8,
    s: 0.6,
    l: 0.5,
    a: 1.0,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn input(node: u64, color: Option<Color>, multiline: bool, editable: bool) -> Op {
    let mut props = TextInputProps::default();
    *props.props.style = Style {
        color,
        ..sized(200.0, 40.0)
    };
    props.default_value = "value".into();
    props.editable = editable;
    if multiline {
        props.multiline = tansy_core::Multiline::new(tansy_core::InputEnter::Newline, 1, None).ok();
    }
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(props)),
    }
}

struct Field<'app> {
    entity: Entity<Surface>,
    cx: &'app mut VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
    palette: Rc<Cell<SelectionColors>>,
    settings: Rc<Cell<CaretSettings>>,
}

/// An active window over `ops`, its palette read from a cell the test can change.
fn field(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Field<'_>, Box<dyn Error>> {
    field_with(app, CaretSettings::DEFAULT, ops)
}

/// An active window over `ops`, its palette and caret settings (starting at `initial`)
/// read from cells the test can change.
fn field_with(
    app: &mut TestAppContext,
    initial: CaretSettings,
    ops: Vec<Op>,
) -> Result<Field<'_>, Box<dyn Error>> {
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    let settings = Rc::new(Cell::new(initial));
    let read_settings = settings.clone();
    app.update(|cx| {
        cx.set_global(TestReader(Rc::new(move |_| read.get())));
        cx.set_global(TestCaretReader(Rc::new(move || read_settings.get())));
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, ops)?;
    cx.run_until_parked();
    Ok(Field {
        entity,
        cx,
        events,
        palette,
        settings,
    })
}

impl Field<'_> {
    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// Advances the executor clock and runs every timer and frame that became due.
    fn advance(&mut self, milliseconds: u64) {
        self.cx
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while self.cx.background_executor.tick() {}
        self.cx.run_until_parked();
    }

    fn read<R>(&mut self, read: impl FnOnce(&Surface) -> R) -> R {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| read(entity.read(cx)))
    }

    fn frames(&mut self) -> u64 {
        self.read(|surface| surface.renderer.frames())
    }

    fn starts(&mut self) -> usize {
        self.read(|surface| surface.caret_timer.starts)
    }

    fn counters(&mut self) -> crate::retained::Counters {
        self.read(|surface| surface.renderer.counters())
    }

    /// The caret geometry the latest recording of `node` placed, whatever its phase.
    fn caret_bounds(&mut self, node: u64, multiline: bool) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.read(|surface| {
            if multiline {
                surface
                    .renderer
                    .painted_multiline_selection(id(node))?
                    .caret
            } else {
                surface.renderer.painted_input(id(node))?.caret
            }
        })
    }

    /// The colour of the caret quad the latest frame drew for `node`, or `None` when it
    /// drew none there.
    fn caret(&mut self, node: u64, multiline: bool) -> Option<Hsla> {
        let caret = self.caret_bounds(node, multiline)?;
        self.cx.update(|window, _| {
            let caret = caret.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == caret)
                .and_then(|quad| quad.background.as_solid())
        })
    }

    /// Changes the caret settings and posts what the system's change notification
    /// would; the surface re-reads them on its own task.
    fn notify_settings(&mut self, settings: CaretSettings) -> TestResult {
        self.settings.set(settings);
        let sender = self.read(|surface| {
            surface
                .selection_colors
                .as_ref()
                .map(|controller| controller.caret_changes.clone())
        });
        sender.ok_or("the window is open")?.try_send(())?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// Re-resolves the palette, as an appearance change, accent change or activation does.
    fn refresh(&mut self, colors: &SelectionColors) {
        self.palette.set(*colors);
        let entity = self.entity.clone();
        self.cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                surface.refresh_selection_colors(window, cx);
            });
        });
        self.cx.run_until_parked();
    }
}

#[test]
fn the_insertion_point_constant_is_the_probed_srgb() {
    let rgba = gpui::Rgba::from(INSERTION_POINT);
    assert!(rgba.r.abs() < 1e-6, "{rgba:?}");
    assert!((rgba.g - 122.0 / 255.0).abs() < 1e-6, "{rgba:?}");
    assert!((rgba.b - 1.0).abs() < 1e-6, "{rgba:?}");
    assert!((rgba.a - 1.0).abs() < 1e-6, "{rgba:?}");
    // One measured value serves both appearances: `AppKit` resolved the same accent.
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    assert_eq!(dark.insertion_point, INSERTION_POINT);
    assert_ne!(INSERTION_POINT, TextInks::LIGHT.label);
}

#[test]
fn an_editable_caret_paints_the_insertion_point_whatever_its_text_colour() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![
            input(INPUT, None, false, true),
            append(0, INPUT),
            input(RED_INPUT, Some(RED), false, true),
            append(0, RED_INPUT),
        ],
    )?;
    field.keys("tab");
    field.keys("tab");
    // `NSTextView.insertionPointColor` stays the accent when `textColor` is set (probe).
    assert_eq!(field.caret(RED_INPUT, false), Some(INSERTION_POINT));
    field.keys("shift-tab");
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    assert_eq!(
        field.caret(RED_INPUT, false),
        None,
        "only the focused input draws one"
    );
    // An appearance or accent refresh repaints the caret in the new colour, no commit.
    let frames = field.frames();
    field.refresh(&SelectionColors {
        insertion_point: PURPLE,
        ..SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark)
    });
    assert_eq!(field.frames(), frames + 1);
    assert_eq!(field.caret(INPUT, false), Some(PURPLE));
    // The value keeps the label ink; only the caret took the insertion point.
    let value = field
        .read(|surface| surface.renderer.painted_input(id(INPUT)))
        .ok_or("the input painted")?;
    assert_eq!(value.color, TextInks::DARK.label);
    field.refresh(&SelectionColors::FALLBACK);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    Ok(())
}

#[test]
fn a_multiline_caret_paints_the_insertion_point_and_blinks() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(MULTILINE, None, true, true), append(0, MULTILINE)],
    )?;
    field.keys("tab");
    assert_eq!(field.caret(MULTILINE, true), Some(INSERTION_POINT));
    field.refresh(&SelectionColors {
        insertion_point: PURPLE,
        ..SelectionColors::FALLBACK
    });
    assert_eq!(field.caret(MULTILINE, true), Some(PURPLE));
    // The refresh frame drew the same caret: the phase did not restart.
    field.advance(725);
    assert!(field.caret_bounds(MULTILINE, true).is_some());
    assert_eq!(field.caret(MULTILINE, true), None);
    field.advance(350);
    assert_eq!(field.caret(MULTILINE, true), Some(PURPLE));
    Ok(())
}

#[test]
fn a_read_only_caret_keeps_its_value_ink_and_never_blinks() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![
            input(READ_ONLY, Some(RED), false, false),
            append(0, READ_ONLY),
        ],
    )?;
    field.keys("tab");
    let red = Hsla::from(gpui::Rgba {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    });
    assert_eq!(field.caret(READ_ONLY, false), Some(red));
    let frames = field.frames();
    field.advance(5_000);
    assert_eq!(field.caret(READ_ONLY, false), Some(red));
    assert_eq!(
        field.frames(),
        frames,
        "nothing wakes for a read-only caret"
    );
    assert_eq!(field.starts(), 0);
    Ok(())
}

#[test]
fn a_focused_caret_blinks_at_the_measured_phases_with_repaints_only() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.events.borrow_mut().clear();
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    assert_eq!(field.starts(), 1, "focus arms the first toggle");
    let (frames, counters) = (field.frames(), field.counters());
    field.advance(724);
    assert_eq!(field.frames(), frames, "no wake before the first toggle");
    field.advance(1);
    assert_eq!(field.frames(), frames + 1);
    assert_eq!(
        field.caret(INPUT, false),
        None,
        "725 ms in, the caret is hidden"
    );
    assert!(
        field.caret_bounds(INPUT, false).is_some(),
        "its geometry is kept"
    );
    field.advance(349);
    assert_eq!(field.caret(INPUT, false), None);
    field.advance(1);
    assert_eq!(field.frames(), frames + 2);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(649);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), None);
    assert_eq!(field.frames(), frames + 3, "one frame per toggle");
    assert_eq!(field.starts(), 4, "one timer per toggle");
    let work = field.counters() - counters;
    assert_eq!(
        (work.layout_writes, work.styled, work.shapes, work.measures),
        (0, 0, 0, 0),
        "a blink lays out and shapes nothing"
    );
    assert!(field.events.borrow().is_empty(), "a blink sends JS nothing");
    Ok(())
}

#[test]
fn an_edit_or_caret_move_shows_the_caret_solid_and_restarts_the_phase() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.advance(725);
    assert_eq!(field.caret(INPUT, false), None);
    field.cx.simulate_input("x");
    field.cx.run_until_parked();
    assert_eq!(
        field.caret(INPUT, false),
        Some(INSERTION_POINT),
        "solid on edit"
    );
    field.advance(724);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(
        field.caret(INPUT, false),
        None,
        "the phase restarted at the edit"
    );
    field.keys("left");
    assert_eq!(
        field.caret(INPUT, false),
        Some(INSERTION_POINT),
        "solid on a move"
    );
    field.advance(724);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), None);
    Ok(())
}

#[test]
fn an_input_method_update_shows_the_caret_solid() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.advance(725);
    assert_eq!(field.caret(INPUT, false), None);
    let entity = field.entity.clone();
    field.cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            gpui::EntityInputHandler::replace_and_mark_text_in_range(
                surface,
                None,
                "に",
                Some(1..1),
                window,
                cx,
            );
        });
    });
    field.cx.run_until_parked();
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    // The marked text's underline keeps the value ink.
    let painted = field
        .read(|surface| surface.renderer.painted_input(id(INPUT)))
        .ok_or("the input painted")?;
    let underline = painted.underline.ok_or("marked text is underlined")?;
    let ink = field.cx.update(|window, _| {
        let underline = underline.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.bounds == underline)
            .and_then(|quad| quad.background.as_solid())
    });
    assert_eq!(ink, Some(TextInks::LIGHT.label));
    field.advance(724);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    Ok(())
}

#[test]
fn nothing_wakes_without_a_blinking_caret() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![
            input(INPUT, None, false, true),
            append(0, INPUT),
            view(
                65610,
                Props {
                    focusable: true,
                    style: sized(100.0, 40.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65610),
        ],
    )?;
    // No focus: no timer and no frame.
    let frames = field.frames();
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, 0));
    // A range selection draws no blink either (`AppKit` hides its caret there).
    field.keys("tab");
    field.keys("cmd-a");
    let (frames, starts) = (field.frames(), field.starts());
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, starts));
    // Focus on a View drops the timer.
    field.keys("right");
    field.keys("tab");
    let focused = field.read(|surface| surface.renderer.focused_input(&surface.tree));
    assert_eq!(focused, None, "the View took focus");
    let (frames, starts) = (field.frames(), field.starts());
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, starts));
    Ok(())
}

#[test]
fn an_inactive_window_hides_the_caret_and_regaining_key_restarts_it_solid() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.advance(725);
    assert_eq!(field.caret(INPUT, false), None);
    field.cx.deactivate_window();
    field.cx.run_until_parked();
    // `AppKit` hides the indicator of a window that is not key (probe).
    assert_eq!(field.caret_bounds(INPUT, false), None);
    let (frames, starts) = (field.frames(), field.starts());
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, starts));
    field.cx.update(|window, _| window.activate_window());
    field.cx.run_until_parked();
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(724);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), None);
    Ok(())
}

#[test]
fn an_input_declared_disabled_keeps_the_read_only_caret() -> TestResult {
    let mut app = TestAppContext::single();
    let mut declared = input(DISABLED, Some(RED), false, true);
    if let Op::Create {
        kind: Kind::TextInput(props),
        ..
    } = &mut declared
    {
        props.props.accessibility = Some(Box::new(Accessibility {
            state: AccessibilityState {
                disabled: true,
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        }));
    }
    let mut field = field(&mut app, vec![declared, append(0, DISABLED)])?;
    field.keys("tab");
    let red = Hsla::from(gpui::Rgba {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    });
    assert_eq!(field.caret(DISABLED, false), Some(red));
    let frames = field.frames();
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, 0));
    assert_eq!(field.caret(DISABLED, false), Some(red));
    Ok(())
}

#[test]
fn a_multiline_caret_scrolled_out_of_view_arms_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = TextInputProps::default();
    *props.props.style = sized(200.0, 40.0);
    props.default_value = (1..=20)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    props.multiline = tansy_core::Multiline::new(tansy_core::InputEnter::Newline, 1, None).ok();
    let mut field = field(
        &mut app,
        vec![
            Op::Create {
                id: id(TALL),
                kind: Kind::TextInput(Box::new(props)),
            },
            append(0, TALL),
        ],
    )?;
    field.keys("tab");
    field.keys("cmd-up");
    assert!(
        field.caret_bounds(TALL, true).is_some(),
        "the caret row is in view"
    );
    assert_eq!(field.starts(), 1);
    // A wheel moves the rows, not the caret, so its row leaves the viewport.
    let center = painted(field.cx, &field.entity, id(TALL))
        .ok_or("the input painted")?
        .center();
    field.cx.simulate_event(gpui::ScrollEvent {
        position: center,
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-500.0))),
        ..Default::default()
    });
    field.cx.run_until_parked();
    assert_eq!(field.caret_bounds(TALL, true), None, "no caret is drawn");
    let (frames, starts) = (field.frames(), field.starts());
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, starts));
    Ok(())
}

const STEADY: CaretSettings = CaretSettings {
    steady: true,
    ..CaretSettings::DEFAULT
};

fn periods(on: f64, off: f64) -> CaretSettings {
    CaretSettings {
        periods: BlinkPeriods::from_milliseconds(on, off),
        steady: false,
    }
}

#[test]
fn the_user_blink_periods_set_the_phases() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field_with(
        &mut app,
        periods(200.0, 800.0),
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    let frames = field.frames();
    // 200 ms on, then 75 ms into the 800 ms off segment, as `AppKit` measured.
    field.advance(274);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), None);
    field.advance(799);
    assert_eq!(field.caret(INPUT, false), None);
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(200);
    assert_eq!(field.caret(INPUT, false), None);
    assert_eq!(field.frames(), frames + 3, "one frame per toggle");
    Ok(())
}

#[test]
fn a_settings_refresh_restarts_the_caret_solid_under_the_new_periods() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.advance(725);
    assert_eq!(field.caret(INPUT, false), None);
    // Activation re-reads the settings with the palette.
    field.settings.set(periods(100.0, 100.0));
    let frames = field.frames();
    field.refresh(&SelectionColors::FALLBACK);
    assert_eq!(field.frames(), frames + 1, "the change repaints");
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    // 100 ms on plus half of a 100 ms off ramp.
    field.advance(149);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), None);
    // An unchanged read repaints nothing.
    let frames = field.frames();
    field.refresh(&SelectionColors::FALLBACK);
    assert_eq!(field.frames(), frames);
    Ok(())
}

#[test]
fn prefer_non_blinking_keeps_the_caret_shown_with_no_timer() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field_with(
        &mut app,
        STEADY,
        vec![
            input(INPUT, None, false, true),
            append(0, INPUT),
            input(MULTILINE, None, true, true),
            append(0, MULTILINE),
        ],
    )?;
    field.keys("tab");
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    let frames = field.frames();
    field.advance(5_000);
    assert_eq!((field.frames(), field.starts()), (frames, 0));
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    // An edit keeps it shown and still arms nothing.
    field.cx.simulate_input("x");
    field.cx.run_until_parked();
    field.advance(5_000);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    assert_eq!(field.starts(), 0);
    field.keys("tab");
    field.advance(5_000);
    assert_eq!(field.caret(MULTILINE, true), Some(INSERTION_POINT));
    assert_eq!(field.starts(), 0);
    Ok(())
}

#[test]
fn the_non_blinking_change_notification_rereads_the_setting() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.advance(725);
    assert_eq!(field.caret(INPUT, false), None);
    let frames = field.frames();
    field.notify_settings(STEADY)?;
    assert_eq!(field.frames(), frames + 1);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    let (frames, starts) = (field.frames(), field.starts());
    field.advance(5_000);
    assert_eq!(
        (field.frames(), field.starts()),
        (frames, starts),
        "the timer was dropped"
    );
    // A notification that changes nothing repaints nothing.
    field.notify_settings(STEADY)?;
    assert_eq!(field.frames(), frames);
    // Turning it off blinks again, from a solid restart.
    field.notify_settings(CaretSettings::DEFAULT)?;
    assert_eq!(field.starts(), starts + 1);
    field.advance(724);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(1);
    assert_eq!(field.caret(INPUT, false), None);
    Ok(())
}

#[test]
fn a_range_selection_hides_an_editable_caret_and_keeps_its_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![
            input(INPUT, None, false, true),
            append(0, INPUT),
            input(MULTILINE, None, true, true),
            append(0, MULTILINE),
        ],
    )?;
    field.keys("tab");
    field.keys("shift-left");
    // `AppKit` hides the insertion point beside a selection (CARET-1 probe).
    assert_eq!(field.caret(INPUT, false), None);
    assert!(
        field.caret_bounds(INPUT, false).is_some(),
        "its geometry is kept"
    );
    let frames = field.frames();
    field.advance(5_000);
    assert_eq!(field.frames(), frames, "nothing wakes beside a selection");
    assert_eq!(field.caret(INPUT, false), None);
    // Collapsing the selection shows it solid and restarts the blink.
    field.keys("right");
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    field.advance(724);
    assert_eq!(field.caret(INPUT, false), Some(INSERTION_POINT));
    // Multiline hides it the same way.
    field.keys("tab");
    assert_eq!(field.caret(MULTILINE, true), Some(INSERTION_POINT));
    field.keys("shift-left");
    assert_eq!(field.caret(MULTILINE, true), None);
    assert!(field.caret_bounds(MULTILINE, true).is_some());
    field.keys("right");
    assert_eq!(field.caret(MULTILINE, true), Some(INSERTION_POINT));
    Ok(())
}

#[test]
fn a_range_selection_hides_the_caret_even_when_it_would_not_blink() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field_with(
        &mut app,
        STEADY,
        vec![input(INPUT, None, false, true), append(0, INPUT)],
    )?;
    field.keys("tab");
    field.keys("cmd-a");
    assert_eq!(field.caret(INPUT, false), None);
    assert!(field.caret_bounds(INPUT, false).is_some());
    Ok(())
}

#[test]
fn a_read_only_caret_stays_beside_a_range_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(
        &mut app,
        vec![
            input(READ_ONLY, Some(RED), false, false),
            append(0, READ_ONLY),
        ],
    )?;
    field.keys("tab");
    field.keys("shift-left");
    let selected = field
        .read(|surface| surface.renderer.painted_input(id(READ_ONLY)))
        .ok_or("the input painted")?;
    assert!(selected.selection.is_some(), "the range is selected");
    let red = Hsla::from(gpui::Rgba {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    });
    assert_eq!(field.caret(READ_ONLY, false), Some(red), "today's rule");
    Ok(())
}
