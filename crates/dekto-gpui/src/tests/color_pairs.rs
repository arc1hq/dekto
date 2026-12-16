//! Colour pairs (HUE-1): a style colour may hold a light and a dark colour, and the window
//! draws the one for its appearance. A change of appearance resolves every node again in
//! one native pass: no batch, no event to JS, no layout, and no transition. Everything
//! here keeps the system palette still, so only the pairs can repaint a window.
use super::animation::{advance, assert_rgba, background, moving, origin, restyle};
use super::support::{TestWindow, hsla};
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, TestReader};
use dekto_core::{
    ActivityIndicatorProps, Color, ColorScheme, ColorValue, DateMode, Opacity, Overlay,
    StepperProps, SystemColor, TextDecorationLine, TextInputProps, WindowExtent, WindowSpec,
};
use gpui::{Hsla, WindowAppearance};

pub(super) const BOX: u64 = 65536;
const RING: u64 = 65537;
const LABEL: u64 = 65538;
const LABEL_TEXT: u64 = 65539;
const LINED: u64 = 65540;
const LINED_SPAN: u64 = 65541;
const LINED_TEXT: u64 = 65542;
const INPUT: u64 = 65543;
const DATE: u64 = 65544;
const SPINNER: u64 = 65545;

/// The window root the two-window test opens beside the main window's root `0`.
const BESIDE: u64 = 1;

const LIGHT: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const DARK: Color = Color {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};
const PAIR: ColorValue = ColorValue::Pair {
    light: LIGHT,
    dark: DARK,
};
/// A second pair that shares no channel with [`PAIR`].
const OTHER: ColorValue = ColorValue::Pair {
    light: Color {
        r: 0,
        g: 255,
        b: 0,
        a: 255,
    },
    dark: Color {
        r: 255,
        g: 255,
        b: 0,
        a: 255,
    },
};

pub(super) fn filled(color: ColorValue, width: f64, height: f64) -> Style {
    Style {
        background: Some(color),
        ..sized(width, height)
    }
}

/// An active window whose system palette is the same in both appearances.
pub(super) fn open(app: &mut TestAppContext) -> TestWindow {
    app.update(|cx| cx.set_global(TestReader(Rc::new(|_, _| SelectionColors::FALLBACK))));
    TestWindow::open(app)
}

/// Makes `scheme` the app's appearance, which no window has read yet.
pub(super) fn force(window: &mut TestWindow, scheme: ColorScheme) {
    let appearance = match scheme {
        ColorScheme::Light => WindowAppearance::Light,
        ColorScheme::Dark => WindowAppearance::Dark,
    };
    window
        .cx
        .cx
        .update(|cx| crate::appearance::force(cx, Some(appearance)));
}

/// What `observe_window_appearance` runs in `window`; the pinned test window cannot
/// dispatch the platform's own callback.
pub(super) fn notice(window: &mut TestWindow) {
    let entity = window.entity.clone();
    window.cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(window, cx);
        });
    });
}

pub(super) fn flip(window: &mut TestWindow, scheme: ColorScheme) {
    force(window, scheme);
    notice(window);
}

/// The border colour of the quad painted over `node`.
pub(super) fn ring(window: &mut TestWindow, node: u64) -> Option<Hsla> {
    let bounds = window.painted(node)?;
    window.cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.bounds == scaled && quad.border_widths != gpui::Edges::default())
            .map(|quad| quad.border_color)
    })
}

/// The colour of the one underline painted inside `node`.
pub(super) fn underline(window: &mut TestWindow, node: u64) -> Option<Hsla> {
    let bounds = window.painted(node)?;
    window.cx.update(|window, _| {
        let bounds = bounds.scale(window.scale_factor());
        let mut lines = window
            .painted_underlines()
            .into_iter()
            .filter(|line| bounds.contains(&line.bounds.origin));
        let line = lines.next()?;
        assert!(lines.next().is_none(), "one underline in {node}");
        Some(line.color)
    })
}

/// One node of each kind that draws a declared style colour, each with `color`.
pub(super) fn every_kind(color: ColorValue) -> Vec<Op> {
    let mut input = TextInputProps {
        default_value: "value".into(),
        ..TextInputProps::default()
    };
    *input.props.style = Style {
        color: Some(color),
        ..sized(200.0, 30.0)
    };
    let mut date = StepperProps {
        date: Some(Box::new(DateMode { arrows: false })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        value: Some(0.0),
        ..StepperProps::default()
    };
    date.props.style.color = Some(color);
    let spinner = ActivityIndicatorProps {
        props: styled(Style {
            color: Some(color),
            ..sized(20.0, 20.0)
        }),
        ..ActivityIndicatorProps::default()
    };
    vec![
        view(BOX, styled(filled(color, 100.0, 20.0))),
        view(
            RING,
            styled(Style {
                border_color: Some(color),
                border_width: Some([number(2.0); 4].into()),
                ..sized(100.0, 20.0)
            }),
        ),
        // Its line takes the text's own colour.
        text(
            LABEL,
            styled(Style {
                color: Some(color),
                text_decoration_line: Some(TextDecorationLine::Underline),
                ..Style::default()
            }),
        ),
        raw(LABEL_TEXT, "label"),
        append(LABEL, LABEL_TEXT),
        // A nested span whose line has a colour of its own.
        text(LINED, Props::default()),
        text(
            LINED_SPAN,
            styled(Style {
                text_decoration_color: Some(color),
                text_decoration_line: Some(TextDecorationLine::Underline),
                ..Style::default()
            }),
        ),
        raw(LINED_TEXT, "lined"),
        append(LINED_SPAN, LINED_TEXT),
        append(LINED, LINED_SPAN),
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(input)),
        },
        Op::Create {
            id: id(DATE),
            kind: Kind::Stepper(Box::new(date)),
        },
        Op::Create {
            id: id(SPINNER),
            kind: Kind::ActivityIndicator(Box::new(spinner)),
        },
        append(0, BOX),
        append(0, RING),
        append(0, LABEL),
        append(0, LINED),
        append(0, INPUT),
        append(0, DATE),
        append(0, SPINNER),
    ]
}

/// Asserts that every node of [`every_kind`] draws `expected`.
#[track_caller]
pub(super) fn assert_every_kind(window: &mut TestWindow, expected: Hsla) {
    assert_eq!(window.fill(BOX), Some(expected), "background");
    assert_eq!(ring(window, RING), Some(expected), "border");
    assert_eq!(underline(window, LABEL), Some(expected), "text");
    assert_eq!(underline(window, LINED), Some(expected), "decoration");
    let input = window.read(|surface| surface.renderer.painted_input(id(INPUT)));
    assert_eq!(input.map(|input| input.color), Some(expected), "input");
    let rows = window.read(|surface| surface.renderer.recorded_date_rows());
    let inks: Vec<Hsla> = rows
        .iter()
        .flat_map(|clipped| clipped.row.runs.iter().map(|(_, color)| *color))
        .collect();
    assert!(!inks.is_empty(), "a date row");
    assert!(inks.iter().all(|ink| *ink == expected), "date: {inks:?}");
    let arcs: Vec<Hsla> = window.paths().iter().map(|path| path.color).collect();
    assert_eq!(arcs, [expected], "spinner");
}

#[test]
fn an_appearance_change_redraws_every_pair_with_no_batch_no_event_and_no_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    window.commit(every_kind(PAIR))?;
    assert_every_kind(&mut window, hsla(LIGHT));
    window.take_events();

    for (scheme, expected) in [(ColorScheme::Dark, DARK), (ColorScheme::Light, LIGHT)] {
        let (before, frames) = (window.counters(), window.frames());
        flip(&mut window, scheme);
        let work = window.counters() - before;
        assert_every_kind(&mut window, hsla(expected));
        assert_eq!(window.frames(), frames + 1, "one frame draws the change");
        // The root and every node that draws, once each: a nested span draws in its
        // paragraph, and a raw text has no colour of its own.
        assert_eq!(work.recolored, 8);
        assert_eq!(work.styled, 0);
        assert_eq!(work.layout_writes, 0);
        assert_eq!(work.measures, 0);
        assert_eq!(work.child_reads, 0);
        assert!(window.take_events().is_empty(), "JS is told nothing");
    }
    Ok(())
}

#[test]
fn a_notice_that_changes_nothing_resolves_and_draws_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    window.commit(every_kind(PAIR))?;
    flip(&mut window, ColorScheme::Dark);
    let (before, frames) = (window.counters(), window.frames());
    notice(&mut window);
    assert_eq!(window.counters(), before);
    assert_eq!(window.frames(), frames);
    Ok(())
}

#[test]
fn a_window_that_opens_in_dark_draws_dark_members_from_its_first_frame() -> TestResult {
    let mut app = TestAppContext::single();
    app.update(|cx| crate::appearance::force(cx, Some(WindowAppearance::Dark)));
    let mut window = open(&mut app);
    window.commit(every_kind(PAIR))?;
    assert_every_kind(&mut window, hsla(DARK));
    assert_eq!(
        window.counters().recolored,
        1,
        "only the root, as it opened"
    );
    Ok(())
}

#[test]
fn a_tween_in_flight_ends_on_the_new_colour_and_the_rest_of_its_motion_goes_on() -> TestResult {
    const PLAIN: u64 = RING;
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    let target = |color, left, opacity| Style {
        background: Some(color),
        opacity: Some(Opacity::new(opacity).expect("test opacity")),
        ..moving([0.0, 0.0, 0.0, left])
    };
    let red = ColorValue::Rgba(LIGHT);
    let blue = ColorValue::Rgba(DARK);
    window.commit(vec![
        view(BOX, styled(target(PAIR, 0.0, 1.0))),
        view(PLAIN, styled(target(red, 0.0, 1.0))),
        append(0, BOX),
        append(0, PLAIN),
    ])?;
    window.commit(vec![
        restyle(BOX, target(OTHER, 40.0, 0.5)),
        restyle(PLAIN, target(blue, 40.0, 1.0)),
    ])?;
    let TestWindow { entity, cx, .. } = &mut window;
    advance(cx, 75);
    next(cx);
    assert_rgba(background(cx, entity, BOX), [0.5, 0.5, 0.0, 0.75]);
    assert_rgba(background(cx, entity, PLAIN), [0.5, 0.0, 0.5, 1.0]);
    assert_eq!(origin(cx, entity, BOX), (20.0, 0.0));

    flip(&mut window, ColorScheme::Dark);
    let TestWindow { entity, cx, .. } = &mut window;
    // The pair is on its new target at once; its opacity and margin are where they were,
    // and a colour that the change leaves alone is still under way.
    assert_rgba(background(cx, entity, BOX), [1.0, 1.0, 0.0, 0.75]);
    assert_rgba(background(cx, entity, PLAIN), [0.5, 0.0, 0.5, 1.0]);
    assert_eq!(origin(cx, entity, BOX), (20.0, 0.0));
    advance(cx, 75);
    next(cx);
    assert_rgba(background(cx, entity, BOX), [1.0, 1.0, 0.0, 0.5]);
    assert_rgba(background(cx, entity, PLAIN), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(origin(cx, entity, BOX), (40.0, 0.0));
    next(cx);
    assert_eq!(next(cx), 0, "nothing runs on");
    Ok(())
}

#[test]
fn a_change_starts_no_transition() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    window.commit(vec![
        view(
            BOX,
            styled(Style {
                background: Some(PAIR),
                ..moving([0.0; 4])
            }),
        ),
        append(0, BOX),
    ])?;
    flip(&mut window, ColorScheme::Dark);
    assert_eq!(window.fill(BOX), Some(hsla(DARK)));
    assert_eq!(next(&mut window.cx), 0);
    Ok(())
}

#[test]
fn an_overlay_that_shows_during_the_change_and_the_base_under_it_both_follow() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    let mut props = styled(filled(PAIR, 100.0, 40.0));
    props.hover_style = Overlay::new(Style {
        background: Some(OTHER),
        ..Style::default()
    });
    window.commit(vec![view(BOX, props), append(0, BOX)])?;
    let ColorValue::Pair { light, dark } = OTHER else {
        return Err("a pair".into());
    };
    let hover = |window: &mut TestWindow, x| {
        window
            .cx
            .simulate_mouse_move(point(px(x), px(20.0)), None, Modifiers::default());
    };
    hover(&mut window, 50.0);
    assert_eq!(window.fill(BOX), Some(hsla(light)));
    flip(&mut window, ColorScheme::Dark);
    assert_eq!(window.fill(BOX), Some(hsla(dark)));
    hover(&mut window, 300.0);
    assert_eq!(window.fill(BOX), Some(hsla(DARK)));
    Ok(())
}

#[test]
fn a_node_that_is_hidden_or_detached_during_the_change_comes_back_in_the_new_colour() -> TestResult
{
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    window.commit(vec![
        view(BOX, styled(filled(PAIR, 100.0, 20.0))),
        view(RING, styled(filled(PAIR, 100.0, 20.0))),
        append(0, BOX),
        append(0, RING),
    ])?;
    window.commit(vec![hide(BOX, true), remove(0, RING)])?;
    flip(&mut window, ColorScheme::Dark);
    window.commit(vec![hide(BOX, false), append(0, RING)])?;
    assert_eq!(window.fill(BOX), Some(hsla(DARK)));
    assert_eq!(window.fill(RING), Some(hsla(DARK)));
    Ok(())
}

#[test]
fn two_windows_draw_their_own_appearance_until_each_has_read_the_change() -> TestResult {
    let mut app = TestAppContext::single();
    let mut main = open(&mut app);
    let extent = |points| WindowExtent::new(points).expect("test extent");
    main.commit(vec![Op::OpenWindow {
        root: id(BESIDE),
        window: WindowSpec::new(extent(400.0), extent(300.0)),
    }])?;
    let mut beside = main.beside(BESIDE);
    main.commit(vec![
        view(BOX, styled(filled(PAIR, 100.0, 20.0))),
        view(RING, styled(filled(PAIR, 100.0, 20.0))),
        append(0, BOX),
        append(BESIDE, RING),
    ])?;
    assert_eq!(main.fill(BOX), Some(hsla(LIGHT)));
    assert_eq!(beside.fill(RING), Some(hsla(LIGHT)));

    force(&mut main, ColorScheme::Dark);
    let before = beside.counters();
    notice(&mut main);
    assert_eq!(main.fill(BOX), Some(hsla(DARK)));
    assert_eq!(beside.fill(RING), Some(hsla(LIGHT)));
    assert_eq!(beside.counters().recolored, before.recolored);
    // A commit in between resolves by the window it lands in, not by the newest one.
    main.commit(vec![
        restyle(BOX, filled(OTHER, 100.0, 20.0)),
        restyle(RING, filled(OTHER, 100.0, 20.0)),
    ])?;
    let ColorValue::Pair { light, dark } = OTHER else {
        return Err("a pair".into());
    };
    assert_eq!(main.fill(BOX), Some(hsla(dark)));
    assert_eq!(beside.fill(RING), Some(hsla(light)));
    notice(&mut beside);
    assert_eq!(beside.fill(RING), Some(hsla(dark)));
    Ok(())
}

/// `rows` labelled boxes, each box and each label with `color`.
fn labelled(rows: u64, color: ColorValue) -> Vec<Op> {
    let mut ops = Vec::new();
    for row in 0..rows {
        let node = BOX + row * 3;
        ops.extend([
            view(node, styled(filled(color, 100.0, 20.0))),
            text(
                node + 1,
                styled(Style {
                    color: Some(color),
                    ..Style::default()
                }),
            ),
            raw(node + 2, "row"),
            append(node + 1, node + 2),
            append(node, node + 1),
            append(0, node),
        ]);
    }
    ops
}

#[test]
fn the_pass_visits_each_live_node_once_however_many_there_are() -> TestResult {
    for rows in [300, 600] {
        let mut app = TestAppContext::single();
        let mut window = open(&mut app);
        window.commit(labelled(rows, PAIR))?;
        let before = window.counters();
        flip(&mut window, ColorScheme::Dark);
        let work = window.counters() - before;
        assert_eq!(work.recolored, 1 + 2 * rows);
        assert_eq!(work.paragraphs, rows);
        // Only what is on screen is shaped again.
        assert!(work.shapes <= 2 * rows, "{} shapes", work.shapes);
        assert_eq!((work.styled, work.layout_writes, work.measures), (0, 0, 0));
    }
    Ok(())
}

#[test]
fn a_commit_does_the_same_work_for_pairs_and_names_as_for_plain_colours() -> TestResult {
    let mut readings = Vec::new();
    for color in [
        ColorValue::Rgba(LIGHT),
        PAIR,
        ColorValue::System(SystemColor::Accent),
    ] {
        let mut app = TestAppContext::single();
        let mut window = open(&mut app);
        let before = window.counters();
        window.commit(labelled(50, color))?;
        let mounted = window.counters() - before;
        let before = window.counters();
        window.commit(vec![restyle(BOX, filled(OTHER, 100.0, 20.0))])?;
        readings.push((mounted, window.counters() - before));
    }
    let [plain, pairs, names] = readings.as_slice() else {
        return Err("three readings".into());
    };
    assert_eq!(plain, pairs);
    assert_eq!(plain, names);
    assert_eq!((pairs.0.recolored, pairs.1.recolored), (0, 0));
    Ok(())
}
