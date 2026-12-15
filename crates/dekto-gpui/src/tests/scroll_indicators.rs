//! Overlay scroll indicators hide at rest (SC-1), from the first frame that draws an
//! area (SC-2). Fake-clock tests drive the production surface: the hold is waited out by
//! the surface timer and only fades draw frames.
use super::{fixtures::*, *};
use dekto_core::{Patch, PropsPatch, Scroll, ViewPatch};
use gpui::{Background, ScaledPixels, ScrollDelta, ScrollEvent, VisualTestContext};
use std::cell::Cell;

const VIEWPORT: u64 = 65536;
const CONTENT: u64 = 65537;
const FIRST_ROW: u64 = 65538;

/// A 200 pt tall vertical scroll container holding 50 rows of 20 pt.
fn list() -> Vec<Op> {
    rows(false)
}

/// `list`, with rows that take keyboard focus when `focusable`.
fn rows(focusable: bool) -> Vec<Op> {
    rows_from(VIEWPORT, focusable)
}

/// `rows` with the container at `base`, its content at `base + 1` and its rows after.
fn rows_from(base: u64, focusable: bool) -> Vec<Op> {
    let content = Style {
        shrink: Some(NonNegative::new(0.0).expect("test number")),
        ..Style::default()
    };
    let mut ops = vec![
        view(
            base,
            Props {
                scroll: Scroll::Vertical,
                style: Style {
                    height: Some(points(200.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        view(base + 1, styled(content)),
    ];
    for index in 0..50 {
        ops.push(view(
            base + 2 + index,
            Props {
                focusable: focusable.into(),
                ..styled(Style {
                    height: Some(points(20.0)),
                    ..Style::default()
                })
            },
        ));
        ops.push(append(base + 1, base + 2 + index));
    }
    ops.push(append(base, base + 1));
    ops.push(append(0, base));
    ops
}

/// Follows a scroller-style reader backed by `setting`, counting its reads.
fn follow(
    cx: &mut VisualTestContext,
    view: &gpui::Entity<Surface>,
    setting: &Rc<Cell<Option<bool>>>,
    reads: &Rc<Cell<usize>>,
) {
    let setting = setting.clone();
    let reads = reads.clone();
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            surface.follow_scroller_style(
                crate::scroller::Preference::new(move || {
                    reads.set(reads.get() + 1);
                    setting.get()
                }),
                cx,
            );
        });
    });
}

/// The indicator colour at `alpha`, as paint composes it with an opaque ancestor chain.
fn shade(alpha: f32) -> Background {
    gpui::hsla(0.0, 0.0, 0.0, 0.35).opacity(alpha).into()
}

/// The backgrounds of the drawn 6 pt vertical indicator bars.
fn bars(cx: &mut VisualTestContext) -> Vec<Background> {
    let scale = cx.update(|window, _| window.scale_factor());
    cx.update(|window, _| window.painted_quads())
        .iter()
        .filter(|quad| quad.bounds.size.width == ScaledPixels(6.0 * scale))
        .map(|quad| quad.background)
        .collect()
}

fn wheel(cx: &mut VisualTestContext, view: &gpui::Entity<Surface>, delta: f32) -> TestResult {
    let viewport = painted(cx, view, id(VIEWPORT)).ok_or("viewport not painted")?;
    wheel_at(cx, viewport.center(), delta);
    Ok(())
}

fn wheel_at(cx: &mut VisualTestContext, position: gpui::Point<gpui::Pixels>, delta: f32) {
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(delta))),
        ..Default::default()
    });
}

fn timer_starts(cx: &mut VisualTestContext, view: &gpui::Entity<Surface>) -> usize {
    cx.update(|_, cx| view.read(cx).indicator_timer.starts)
}

/// Mounts the list under overlay scrollers: it rests hidden from its first frame.
fn mounted_at_rest(cx: &mut VisualTestContext, view: &gpui::Entity<Surface>) -> TestResult {
    mounted_rows_at_rest(cx, view, false)
}

/// `mounted_at_rest` with `rows(focusable)`.
fn mounted_rows_at_rest(
    cx: &mut VisualTestContext,
    view: &gpui::Entity<Surface>,
    focusable: bool,
) -> TestResult {
    let (setting, reads) = (Rc::new(Cell::new(Some(true))), Rc::new(Cell::new(0)));
    follow(cx, view, &setting, &reads);
    commit(cx, view, rows(focusable))?;
    assert_quiet(cx, view);
    Ok(())
}

/// Asserts that the frame just drawn shows no indicator and left nothing to run: no
/// indicator state, no clock read for it, no frame requested and no timer armed.
fn assert_quiet(cx: &mut VisualTestContext, view: &gpui::Entity<Surface>) {
    assert!(bars(cx).is_empty(), "no indicator is drawn");
    assert!(
        cx.update(|_, cx| view.read(cx).renderer.indicators_idle()),
        "no indicator state and no frame clock"
    );
    assert_eq!(next(cx), 0, "no frame is requested");
    assert_eq!(timer_starts(cx, view), 0, "no indicator timer is armed");
}

/// Asserts that a window at rest neither draws nor requests anything for a while.
fn assert_at_rest(cx: &mut VisualTestContext, view: &gpui::Entity<Surface>) {
    let (before, starts) = (frames(cx, view), timer_starts(cx, view));
    advance(cx, 10_000);
    assert_eq!(next(cx), 0);
    assert_eq!(frames(cx, view), before);
    assert_eq!(timer_starts(cx, view), starts);
    assert!(bars(cx).is_empty());
}

// AppKit shows no knob when a scroll view first appears, at launch or after (CUA-5: 3
// launches, a new NSScrollView and 3 new windows), so neither does Dekto.
#[test]
fn a_first_drawn_overflowing_scroll_view_shows_nothing_and_requests_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (setting, reads) = (Rc::new(Cell::new(Some(true))), Rc::new(Cell::new(0)));
    follow(cx, &view, &setting, &reads);
    assert_eq!(reads.get(), 1);
    commit(cx, &view, list())?;
    assert_quiet(cx, &view);
    assert_at_rest(cx, &view);
    cx.update(|window, _| window.refresh());
    assert_quiet(cx, &view);
    assert_eq!(reads.get(), 1, "the style is not read per frame");
    // It overflows and draws its bar once scrolled.
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    Ok(())
}

#[test]
fn a_first_drawn_overflowing_list_shows_nothing_and_requests_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (setting, reads) = (Rc::new(Cell::new(Some(true))), Rc::new(Cell::new(0)));
    follow(cx, &view, &setting, &reads);
    let mut ops = vec![
        super::fixtures::view(
            VIEWPORT,
            Props {
                list: Some(Box::new(dekto_core::ListConfig {
                    outline: false,
                    row_metadata: dekto_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: dekto_core::ListAxis::Vertical,
                    extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(20.0)?),
                    overscan: None,
                    stick_to_end: false,
                })),
                style: sized(200.0, 200.0).into(),
                ..Props::default()
            },
        ),
        append(0, VIEWPORT),
    ];
    for index in 0..50 {
        ops.push(super::fixtures::view(FIRST_ROW + index, Props::default()));
        ops.push(append(VIEWPORT, FIRST_ROW + index));
    }
    commit(cx, &view, ops)?;
    assert_quiet(cx, &view);
    assert_at_rest(cx, &view);
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)], "the list overflows");
    Ok(())
}

#[test]
fn a_scroll_view_mounted_after_launch_shows_nothing_and_requests_nothing() -> TestResult {
    const REPLACEMENT: u64 = 70_000;
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    // A remount: the area is destroyed and a new one takes its place.
    let mut ops = vec![
        Op::Remove {
            parent: id(0),
            child: id(VIEWPORT),
        },
        Op::Destroy { id: id(VIEWPORT) },
    ];
    ops.extend(rows_from(REPLACEMENT, false));
    commit(cx, &view, ops)?;
    assert_quiet(cx, &view);
    assert_at_rest(cx, &view);
    let replacement = painted(cx, &view, id(REPLACEMENT)).ok_or("replacement not painted")?;
    wheel_at(cx, replacement.center(), -100.0);
    assert_eq!(bars(cx), [shade(1.0)], "the new area overflows");
    Ok(())
}

#[test]
fn scrolling_shows_at_once_and_holds_until_half_a_second_after_the_last_scroll() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(next(cx), 0, "no frames during the hold");
    advance(cx, 400);
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    let before = frames(cx, &view);
    advance(cx, 499);
    assert_eq!(
        frames(cx, &view),
        before,
        "the first hold's end was cancelled"
    );
    assert_eq!(next(cx), 0);
    advance(cx, 1);
    assert_eq!(frames(cx, &view), before + 1);
    assert_eq!(bars(cx), [shade(1.0)]);
    // Scrolling during the fade shows it fully again and restarts the hold.
    advance(cx, 125);
    assert_eq!(next(cx), 1);
    assert_eq!(bars(cx), [shade(0.5)]);
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    next(cx); // The frame the fade queued before the wheel.
    assert_eq!(next(cx), 0);
    advance(cx, 500);
    advance(cx, 250);
    assert_eq!(next(cx), 1);
    assert!(bars(cx).is_empty());
    assert_at_rest(cx, &view);
    // A wheel that moves nothing (at the top edge) shows nothing.
    wheel(cx, &view, 10_000.0)?;
    advance(cx, 2000);
    next(cx);
    next(cx);
    wheel(cx, &view, 100.0)?;
    assert!(bars(cx).is_empty());
    Ok(())
}

#[test]
fn hover_holds_a_shown_indicator_and_leaving_restarts_the_hold() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    let viewport = painted(cx, &view, id(VIEWPORT)).ok_or("viewport not painted")?;
    let strip = point(viewport.right() - px(5.0), viewport.center().y);
    // A hidden indicator ignores the pointer over its strip.
    let before = frames(cx, &view);
    cx.simulate_mouse_move(strip, None, Modifiers::default());
    assert_eq!(frames(cx, &view), before);
    assert!(bars(cx).is_empty());
    cx.simulate_mouse_move(viewport.center(), None, Modifiers::default());
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    cx.simulate_mouse_move(strip, None, Modifiers::default());
    advance(cx, 5000);
    assert_eq!(next(cx), 0);
    assert_eq!(bars(cx), [shade(1.0)], "held while hovered");
    cx.simulate_mouse_move(viewport.center(), None, Modifiers::default());
    let before = frames(cx, &view);
    advance(cx, 499);
    assert_eq!(frames(cx, &view), before);
    assert_eq!(bars(cx), [shade(1.0)]);
    advance(cx, 1);
    assert_eq!(next(cx), 1, "the fade starts half a second after leaving");
    // Hovering the fading indicator shows it again; leaving the window releases it.
    cx.simulate_mouse_move(strip, None, Modifiers::default());
    assert_eq!(bars(cx), [shade(1.0)]);
    cx.simulate_event(gpui::MouseExitEvent {
        position: strip,
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    next(cx);
    advance(cx, 500);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    assert_at_rest(cx, &view);
    Ok(())
}

#[test]
fn legacy_scrollers_always_show_and_activation_rereads_the_style() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (setting, reads) = (Rc::new(Cell::new(Some(false))), Rc::new(Cell::new(0)));
    follow(cx, &view, &setting, &reads);
    commit(cx, &view, list())?;
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(next(cx), 0);
    advance(cx, 5000);
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(timer_starts(cx, &view), 0);
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(next(cx), 0);
    assert_eq!(timer_starts(cx, &view), 0);

    // System Settings changes while another app is active; activation reads it.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let before = reads.get();
    cx.deactivate_window();
    assert_eq!(reads.get(), before);
    setting.set(Some(true));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(reads.get(), before + 1);
    assert!(bars(cx).is_empty(), "overlay hides a resting bar");
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);

    // Back to legacy, and a reader that reports nothing keeps the last style.
    cx.deactivate_window();
    setting.set(Some(false));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(bars(cx), [shade(1.0)]);
    cx.deactivate_window();
    setting.set(None);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    advance(cx, 5000);
    assert_eq!(bars(cx), [shade(1.0)]);
    Ok(())
}

#[test]
fn reduce_motion_skips_the_fade_and_the_timer_alone_hides() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (setting, reads) = (Rc::new(Cell::new(Some(true))), Rc::new(Cell::new(0)));
    follow(cx, &view, &setting, &reads);
    commit(cx, &view, list())?;
    assert_quiet(cx, &view);
    assert_at_rest(cx, &view);
    wheel(cx, &view, -100.0)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(next(cx), 0);
    let before = frames(cx, &view);
    advance(cx, 499);
    assert_eq!(frames(cx, &view), before);
    advance(cx, 1);
    assert!(
        bars(cx).is_empty(),
        "hidden by the timer's frame, with no fade"
    );
    assert_eq!(next(cx), 0);
    assert_at_rest(cx, &view);
    Ok(())
}

#[test]
fn a_keyboard_focus_reveal_shows_the_indicator_and_one_that_moves_nothing_does_not() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_rows_at_rest(cx, &view, true)?;
    // Rows 0 to 9 fill the 200 pt viewport: focusing them scrolls nothing.
    for _ in 0..10 {
        cx.simulate_keystrokes("tab");
        assert!(bars(cx).is_empty());
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).renderer.scroll_offset(id(VIEWPORT)))
            .map(|offset| offset.y),
        Some(px(0.0))
    );
    cx.simulate_keystrokes("tab");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).renderer.scroll_offset(id(VIEWPORT)))
            .map(|offset| offset.y),
        Some(px(20.0))
    );
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(next(cx), 0);
    advance(cx, 500);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    Ok(())
}

#[test]
fn a_scroll_request_shows_the_indicator_and_one_that_moves_nothing_does_not() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    let to = |offset, animated| -> Result<Vec<Op>, Box<dyn Error>> {
        let target = dekto_core::ScrollTarget::Offset(dekto_core::ScrollOffset::new(offset)?);
        Ok(vec![super::commit_requests::scroll(
            VIEWPORT, target, animated,
        )])
    };
    commit(cx, &view, to(0.0, true)?)?;
    assert!(bars(cx).is_empty());
    assert_eq!((next(cx), timer_starts(cx, &view)), (0, 0));
    commit(cx, &view, to(100.0, false)?)?;
    assert_eq!(bars(cx), [shade(1.0)]);
    advance(cx, 500);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    // An animated one shows it while it travels, and the hold starts at its end.
    commit(cx, &view, to(300.0, true)?)?;
    for _ in 0..5 {
        advance(cx, 50);
        next(cx);
        assert_eq!(bars(cx), [shade(1.0)]);
    }
    advance(cx, 499);
    assert_eq!(bars(cx), [shade(1.0)]);
    advance(cx, 1);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    Ok(())
}

#[test]
fn content_that_a_view_follows_shows_no_indicator() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    let sticky = PropsPatch {
        view: ViewPatch {
            stick_to_end: Patch::Set(true),
            ..ViewPatch::default()
        }
        .into(),
        ..PropsPatch::default()
    };
    let end = dekto_core::ScrollTarget::End;
    commit(
        cx,
        &view,
        vec![
            patch(VIEWPORT, sticky),
            super::commit_requests::scroll(VIEWPORT, end, false),
        ],
    )?;
    advance(cx, 500);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    let offset = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.read(cx).renderer.scroll_offset(id(VIEWPORT)))
            .map(|offset| offset.y)
    };
    assert_eq!(offset(cx), Some(px(800.0)));
    let row = FIRST_ROW + 50;
    let added = styled(Style {
        height: Some(points(20.0)),
        ..Style::default()
    });
    commit(
        cx,
        &view,
        vec![self::view(row, added), append(CONTENT, row)],
    )?;
    assert_eq!(offset(cx), Some(px(820.0)));
    assert_at_rest(cx, &view);
    Ok(())
}

#[test]
fn a_wheel_under_a_still_pointer_on_the_strip_holds_the_bar() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    let viewport = painted(cx, &view, id(VIEWPORT)).ok_or("viewport not painted")?;
    let strip = point(viewport.right() - px(5.0), viewport.center().y);
    // No pointer move follows the wheel: the frame resolves hover against its strips.
    wheel_at(cx, strip, -100.0);
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(
        timer_starts(cx, &view),
        0,
        "a hovered bar has no deadline to wait for"
    );
    advance(cx, 2000);
    assert_eq!(next(cx), 0);
    assert_eq!(
        bars(cx),
        [shade(1.0)],
        "held while the pointer rests on the strip"
    );
    cx.simulate_mouse_move(viewport.center(), None, Modifiers::default());
    advance(cx, 500);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    assert_at_rest(cx, &view);
    Ok(())
}

#[test]
fn growing_content_at_rest_shows_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mounted_at_rest(cx, &view)?;
    let starts = timer_starts(cx, &view);
    let mut ops = Vec::new();
    for index in 50..100 {
        ops.push(super::fixtures::view(
            FIRST_ROW + index,
            styled(Style {
                height: Some(points(20.0)),
                ..Style::default()
            }),
        ));
        ops.push(append(CONTENT, FIRST_ROW + index));
    }
    commit(cx, &view, ops)?;
    assert!(bars(cx).is_empty());
    assert_eq!(next(cx), 0);
    assert_eq!(timer_starts(cx, &view), starts);
    assert_at_rest(cx, &view);
    Ok(())
}

#[test]
fn a_multiline_input_hides_its_bar_at_rest_and_shows_it_while_scrolling() -> TestResult {
    const INPUT: u64 = 65536;
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (setting, reads) = (Rc::new(Cell::new(Some(true))), Rc::new(Cell::new(0)));
    follow(cx, &view, &setting, &reads);
    // Three 20 pt rows tall, ten lines long.
    let mut field = dekto_core::TextInputProps {
        multiline: Some(dekto_core::Multiline::new(
            dekto_core::InputEnter::Newline,
            1,
            Some(3),
        )?),
        default_value: (0..10)
            .map(|line| format!("l{line}"))
            .collect::<Vec<_>>()
            .join("\n"),
        ..dekto_core::TextInputProps::default()
    };
    field.props.style.width = Some(points(200.0));
    field.props.style.line_height = Some(NonNegative::new(20.0)?);
    field.props.style.shrink = Some(NonNegative::new(0.0)?);
    commit(
        cx,
        &view,
        vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(field)),
            },
            append(0, INPUT),
        ],
    )?;
    assert_quiet(cx, &view);
    assert_at_rest(cx, &view);
    let field = painted(cx, &view, id(INPUT)).ok_or("input not painted")?;
    wheel_at(cx, field.center(), -20.0);
    assert_eq!(bars(cx), [shade(1.0)]);
    assert_eq!(next(cx), 0);
    advance(cx, 500);
    advance(cx, 250);
    next(cx);
    assert!(bars(cx).is_empty());
    assert_at_rest(cx, &view);
    Ok(())
}
