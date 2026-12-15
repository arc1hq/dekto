//! `scroll_list` requests for Views, carried out by the renderer (CTL-1): where a jump
//! lands, how an animated request travels on the fake clock, and what ends it. `focus`
//! covers reveals and requests together, `places` the windows, layers and lists a View can
//! be in, and `hostile` the work a bundle can ask for. `stick`, `at_end` and `model` cover what
//! a View does at its end: `stick_to_end` and `at_end_change`.
use super::commit_requests::{list, scroll};
use super::support::TestWindow;
use super::{fixtures::*, *};
use dekto_core::{NonNegative, Patch, PropsPatch, Scroll, ScrollOffset, ScrollTarget};

pub(super) mod at_end;
mod focus;
pub(super) mod hostile;
mod model;
mod places;
mod stick;

/// A 100 x 100 View scrolling vertically, and its 1,000-point content: it ends at 900.
const VIEW: u64 = 65_600;
const CONTENT: u64 = 65_601;
/// Free for a test's own elements.
const MORE: u64 = 65_700;

/// `width` x `height` points that flex layout never shrinks.
pub(super) fn fixed(width: f64, height: f64) -> Style {
    Style {
        shrink: Some(NonNegative::ZERO),
        ..sized(width, height)
    }
}

/// A 100 x 100 View scrolling along `axis`.
pub(super) fn scroller(axis: Scroll) -> Props {
    Props {
        scroll: axis,
        ..styled(fixed(100.0, 100.0))
    }
}

/// Scroller `node` in `parent`, with `content` of 100 x 1,000 points.
pub(super) fn scrolled(parent: u64, node: u64, content: u64) -> Vec<Op> {
    vec![
        view(node, scroller(Scroll::Vertical)),
        append(parent, node),
        view(content, styled(fixed(100.0, 1_000.0))),
        append(node, content),
    ]
}

fn opened(app: &mut TestAppContext) -> TestWindow {
    TestWindow::new(app, scrolled(0, VIEW, CONTENT)).unwrap()
}

fn to(node: u64, offset: f64, animated: bool) -> Op {
    let offset = ScrollOffset::new(offset).unwrap();
    scroll(node, ScrollTarget::Offset(offset), animated)
}

fn to_end(node: u64, animated: bool) -> Op {
    scroll(node, ScrollTarget::End, animated)
}

pub(super) fn resize(node: u64, width: f64, height: f64) -> Op {
    patch(
        node,
        PropsPatch {
            style: Patch::Set(fixed(width, height).into()),
            ..PropsPatch::default()
        },
    )
}

fn scroll_along(node: u64, axis: Scroll) -> Op {
    patch(
        node,
        PropsPatch {
            scroll: Patch::Set(axis),
            ..PropsPatch::default()
        },
    )
}

/// `node`'s horizontal and vertical offsets; `None` while it has no scroll state.
fn offsets(window: &mut TestWindow, node: u64) -> Option<(f32, f32)> {
    window
        .read(|surface| surface.renderer.scroll_offset(id(node)))
        .map(|offset| (offset.x.into(), offset.y.into()))
}

#[track_caller]
fn assert_at(window: &mut TestWindow, node: u64, expected: f32) {
    let (x, y) = offsets(window, node).expect("the View scrolls");
    assert!(
        x.abs() < 0.01 && (y - expected).abs() < 0.01,
        "{node} is at ({x}, {y}), not {expected}"
    );
}

/// The share of the way an animated request has gone after `milliseconds` of its 250.
fn travelled(milliseconds: f32) -> f32 {
    1.0 - (1.0 - milliseconds / 250.0).powi(5)
}

/// Asserts that nothing waits or travels: no frame is asked for, and a frame drawn anyway
/// looks at no request.
#[track_caller]
fn assert_at_rest(window: &mut TestWindow) {
    assert_eq!(window.step(16), 0, "a frame was asked for");
    let before = window.counters();
    window.draw();
    assert_eq!((window.counters() - before).scroll_requests, 0);
}

/// [`assert_at_rest`] after something ended a travel. The last frame that travelled has
/// asked for one more, which comes and asks for none.
#[track_caller]
fn assert_ended(window: &mut TestWindow) {
    assert!(window.step(16) <= 1);
    assert_at_rest(window);
}

#[gpui::test]
fn a_jump_lands_on_the_new_end_in_the_frame_that_first_draws_the_content(app: &mut TestAppContext) {
    let mut ops = scrolled(0, VIEW, CONTENT);
    ops.push(to_end(VIEW, false));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_at(&mut window, VIEW, 900.0);
    assert_at_rest(&mut window);

    let frames = window.frames();
    window
        .commit(vec![
            // Before the content it must wait for, as a batch may order it.
            to_end(VIEW, false),
            view(MORE, styled(fixed(100.0, 200.0))),
            append(VIEW, MORE),
        ])
        .unwrap();
    assert_eq!(window.frames(), frames + 1, "one frame draws the commit");
    assert_at(&mut window, VIEW, 1_100.0);
    let viewport = window.bounds(VIEW).unwrap();
    let added = window.bounds(MORE).unwrap();
    assert_eq!(added.bottom(), viewport.bottom());

    window.commit(vec![to(VIEW, 250.0, false)]).unwrap();
    assert_at(&mut window, VIEW, 250.0);
    assert_at_rest(&mut window);
}

#[gpui::test]
fn a_jump_goes_to_the_nearest_offset_the_view_can_reach(app: &mut TestAppContext) {
    const WIDE: u64 = MORE;
    const EMPTY: u64 = MORE + 2;
    const FURTHEST: f64 = 1_125_899_906_842_624.0;

    let mut ops = scrolled(0, VIEW, CONTENT);
    ops.extend([
        view(WIDE, scroller(Scroll::Horizontal)),
        append(0, WIDE),
        view(WIDE + 1, styled(fixed(400.0, 100.0))),
        append(WIDE, WIDE + 1),
        view(EMPTY, scroller(Scroll::Vertical)),
        append(0, EMPTY),
    ]);
    let mut window = TestWindow::new(app, ops).unwrap();
    for animated in [false, true] {
        window
            .commit(vec![
                to(VIEW, FURTHEST, animated),
                to(WIDE, FURTHEST, animated),
                to(EMPTY, FURTHEST, animated),
            ])
            .unwrap();
        window.step(250);
        assert_at(&mut window, VIEW, 900.0);
        assert_eq!(offsets(&mut window, WIDE), Some((300.0, 0.0)));
        assert_eq!(offsets(&mut window, EMPTY), Some((0.0, 0.0)));
        assert_at_rest(&mut window);
        window
            .commit(vec![
                to(VIEW, 0.0, false),
                to(WIDE, 120.0, false),
                to_end(EMPTY, animated),
            ])
            .unwrap();
        assert_at(&mut window, VIEW, 0.0);
        assert_eq!(offsets(&mut window, WIDE), Some((120.0, 0.0)));
        assert_at_rest(&mut window);
    }
}

#[gpui::test]
fn an_animated_request_eases_out_over_250_ms_and_then_asks_for_no_frame(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to(VIEW, 500.0, true)]).unwrap();
    // The frame that draws the commit starts the clock, however late it comes.
    assert_at(&mut window, VIEW, 0.0);
    for milliseconds in [50.0_f32, 100.0, 150.0, 200.0] {
        assert_eq!(window.step(50), 1, "one frame is asked for at a time");
        assert_at(&mut window, VIEW, 500.0 * travelled(milliseconds));
    }
    // A second frame at one time draws the same position.
    window.draw();
    assert_at(&mut window, VIEW, 500.0 * travelled(200.0));
    assert!(window.step(50) >= 1);
    assert_at(&mut window, VIEW, 500.0);
    let frames = window.frames();
    assert_eq!(window.step(50), 0, "the frame that arrives asks for none");
    assert_eq!(window.frames(), frames);
    assert_at_rest(&mut window);

    // A stall lands at once, and a frame later than the end never overshoots.
    window.commit(vec![to(VIEW, 0.0, true)]).unwrap();
    window.step(5_000);
    assert_at(&mut window, VIEW, 0.0);
    assert_at_rest(&mut window);
}

#[gpui::test]
fn the_end_is_read_again_in_every_frame(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    window.step(50);
    assert_at(&mut window, VIEW, 900.0 * travelled(50.0));
    window
        .commit(vec![resize(CONTENT, 100.0, 1_500.0)])
        .unwrap();
    assert_at(&mut window, VIEW, 1_400.0 * travelled(50.0));
    window.step(50);
    assert_at(&mut window, VIEW, 1_400.0 * travelled(100.0));
    window.commit(vec![resize(CONTENT, 100.0, 300.0)]).unwrap();
    assert_at(&mut window, VIEW, 200.0 * travelled(100.0));
    window.step(150);
    assert_at(&mut window, VIEW, 200.0);

    // An offset that the content stops and starts reaching on the way.
    window.commit(vec![to(VIEW, 0.0, false)]).unwrap();
    window.commit(vec![to(VIEW, 600.0, true)]).unwrap();
    window.step(125);
    assert_at(&mut window, VIEW, 200.0 * travelled(125.0));
    window
        .commit(vec![resize(CONTENT, 100.0, 1_000.0)])
        .unwrap();
    window.step(125);
    assert_at(&mut window, VIEW, 600.0);
    assert_at_rest(&mut window);
}

#[gpui::test]
fn a_view_that_shrinks_under_a_travel_stays_in_its_content(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to_end(VIEW, false)]).unwrap();
    window.commit(vec![to(VIEW, 100.0, true)]).unwrap();
    window.step(25);
    window.commit(vec![resize(CONTENT, 100.0, 350.0)]).unwrap();
    // The way from 900 to 100 is at 572 here, past what is left.
    assert_at(&mut window, VIEW, 250.0);
    window.step(225);
    assert_at(&mut window, VIEW, 100.0);
}

#[gpui::test]
fn a_request_for_where_the_view_is_starts_nothing(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to(VIEW, 300.0, false)]).unwrap();
    window.commit(vec![to(VIEW, 300.0, true)]).unwrap();
    assert_at_rest(&mut window);
    window.commit(vec![to_end(VIEW, false)]).unwrap();
    for animated in [false, true] {
        window.commit(vec![to_end(VIEW, animated)]).unwrap();
        assert_at(&mut window, VIEW, 900.0);
        assert_at_rest(&mut window);
    }
}

#[gpui::test]
fn reduce_motion_jumps_and_lands_a_travel_under_way(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    window.step(50);
    window.cx.update(|_, cx| cx.set_reduce_motion(true));
    window.step(1);
    assert_at(&mut window, VIEW, 900.0);
    assert_ended(&mut window);

    window.commit(vec![to(VIEW, 100.0, true)]).unwrap();
    assert_at(&mut window, VIEW, 100.0);
    assert_ended(&mut window);
}

#[gpui::test]
fn a_wheel_that_moves_the_view_ends_its_travel_there(app: &mut TestAppContext) {
    let mut window = opened(app);
    let inside = window.bounds(VIEW).unwrap().center();
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    // At the start the wheel has nothing to reveal above, so it moves nothing.
    window.wheel(inside, 30.0);
    window.step(50);
    assert_at(&mut window, VIEW, 900.0 * travelled(50.0));
    window.wheel(inside, 30.0);
    assert_at(&mut window, VIEW, 900.0 * travelled(50.0) - 30.0);
    window.step(50);
    assert_at(&mut window, VIEW, 900.0 * travelled(50.0) - 30.0);
    assert_ended(&mut window);
}

#[gpui::test]
fn a_wheel_before_the_first_frame_ends_an_animated_request_but_not_a_jump(
    app: &mut TestAppContext,
) {
    let mut window = opened(app);
    window.commit(vec![to(VIEW, 200.0, false)]).unwrap();
    let inside = window.bounds(VIEW).unwrap().center();
    for (animated, expected) in [(true, 210.0), (false, 900.0)] {
        // Between the commit and its frame, which the end of the update draws.
        window.cx.update(|_, cx| {
            window.entity.update(cx, |surface, cx| {
                surface
                    .apply(batch(vec![to_end(VIEW, animated)]), cx)
                    .unwrap();
                assert!(surface.renderer.scroll(inside, point(px(0.0), px(-10.0))));
            });
        });
        assert_at(&mut window, VIEW, expected);
        assert_at_rest(&mut window);
    }
}

#[gpui::test]
fn a_new_request_goes_on_from_where_the_old_one_is(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    window.step(50);
    let turned = 900.0 * travelled(50.0);
    window.commit(vec![to(VIEW, 0.0, true)]).unwrap();
    assert_at(&mut window, VIEW, turned);
    window.step(50);
    assert_at(&mut window, VIEW, turned * (1.0 - travelled(50.0)));
    window.commit(vec![to(VIEW, 450.0, false)]).unwrap();
    assert_at(&mut window, VIEW, 450.0);
    assert_ended(&mut window);

    // A request for where the view is right now stops it there.
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    window.step(50);
    let (_, here) = offsets(&mut window, VIEW).unwrap();
    window.commit(vec![to(VIEW, here.into(), true)]).unwrap();
    assert_at(&mut window, VIEW, here);
    assert_ended(&mut window);

    // One that comes before every frame still gets there.
    window.commit(vec![to(VIEW, 0.0, false)]).unwrap();
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    let mut last = 0.0;
    for _ in 0..10 {
        window.wake(16);
        window.commit(vec![to_end(VIEW, true)]).unwrap();
        let (_, now) = offsets(&mut window, VIEW).unwrap();
        assert!(now > last, "{now} after {last}");
        last = now;
    }
}

#[gpui::test]
fn hiding_the_view_or_taking_its_axis_drops_its_travel(app: &mut TestAppContext) {
    let mut window = opened(app);
    let at = 900.0 * travelled(50.0);
    let start = |window: &mut TestWindow| {
        window.commit(vec![to(VIEW, 0.0, false)]).unwrap();
        window.commit(vec![to_end(VIEW, true)]).unwrap();
        window.step(50);
        assert_at(window, VIEW, at);
    };

    start(&mut window);
    window.commit(vec![hide(VIEW, true)]).unwrap();
    assert_ended(&mut window);
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, at);
    assert_ended(&mut window);

    start(&mut window);
    window
        .commit(vec![scroll_along(VIEW, Scroll::None)])
        .unwrap();
    assert_eq!(offsets(&mut window, VIEW), None);
    assert_ended(&mut window);
    window
        .commit(vec![scroll_along(VIEW, Scroll::Vertical)])
        .unwrap();
    assert_at(&mut window, VIEW, 0.0);
    assert_ended(&mut window);

    for axis in [Scroll::Both, Scroll::Horizontal] {
        start(&mut window);
        window.commit(vec![scroll_along(VIEW, axis)]).unwrap();
        window.step(50);
        let kept = if axis == Scroll::Both { at } else { 0.0 };
        assert_at(&mut window, VIEW, kept);
        assert_ended(&mut window);
        window
            .commit(vec![scroll_along(VIEW, Scroll::Vertical)])
            .unwrap();
    }

    // A list keeps its position in its own state, and the travel must not reach it.
    start(&mut window);
    window
        .commit(vec![patch(
            VIEW,
            PropsPatch {
                list: Some(Box::new(Patch::Set(list()))),
                scroll: Patch::Reset,
                ..PropsPatch::default()
            },
        )])
        .unwrap();
    assert_ended(&mut window);

    window.commit(vec![remove(0, VIEW)]).unwrap();
    window
        .commit(vec![
            remove(VIEW, CONTENT),
            Op::Destroy { id: id(CONTENT) },
            Op::Destroy { id: id(VIEW) },
        ])
        .unwrap();
    assert_ended(&mut window);
}

#[gpui::test]
fn destroying_or_detaching_the_view_drops_its_travel(app: &mut TestAppContext) {
    let mut window = opened(app);
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    window.step(50);
    window.commit(vec![remove(0, VIEW)]).unwrap();
    assert_ended(&mut window);
    window
        .commit(vec![append(0, VIEW), to_end(VIEW, true)])
        .unwrap();
    assert!(window.step(50) >= 1);
    window
        .commit(vec![
            remove(0, VIEW),
            remove(VIEW, CONTENT),
            Op::Destroy { id: id(CONTENT) },
            Op::Destroy { id: id(VIEW) },
        ])
        .unwrap();
    assert_ended(&mut window);
}

#[gpui::test]
fn nested_views_each_follow_their_own_request(app: &mut TestAppContext) {
    const OUTER: u64 = MORE;
    const TAIL: u64 = MORE + 1;
    let mut ops = vec![view(OUTER, scroller(Scroll::Vertical)), append(0, OUTER)];
    ops.extend([view(TAIL, styled(fixed(100.0, 400.0)))]);
    // Identifiers rise in creation order, so the inner one is made under its own.
    let inner = MORE + 10;
    ops.extend(scrolled(OUTER, inner, inner + 1));
    ops.push(append(OUTER, TAIL));
    let mut window = TestWindow::new(app, ops).unwrap();
    let inside = window.bounds(inner).unwrap().center();

    window.commit(vec![to_end(inner, false)]).unwrap();
    assert_at(&mut window, inner, 900.0);
    assert_at(&mut window, OUTER, 0.0);
    window
        .commit(vec![to(inner, 100.0, false), to_end(OUTER, true)])
        .unwrap();
    window.step(25);
    assert_at(&mut window, inner, 100.0);
    assert_at(&mut window, OUTER, 400.0 * travelled(25.0));

    // A wheel that only the inner view takes leaves the outer one travelling.
    window
        .commit(vec![to(OUTER, 0.0, false), to(inner, 880.0, false)])
        .unwrap();
    window.commit(vec![to(OUTER, 50.0, true)]).unwrap();
    window.wheel(inside, -10.0);
    window.step(25);
    assert_at(&mut window, inner, 890.0);
    assert_at(&mut window, OUTER, 50.0 * travelled(25.0));
    // What the inner one cannot take moves the outer one, and ends its travel.
    window.wheel(inside, -15.0);
    assert_at(&mut window, inner, 900.0);
    assert_at(&mut window, OUTER, 50.0 * travelled(25.0) + 5.0);
    assert_ended(&mut window);
}

#[gpui::test]
fn a_request_republishes_accessibility_only_if_it_moves_the_view(app: &mut TestAppContext) {
    let mut ops = scrolled(0, VIEW, CONTENT);
    ops.extend([view(MORE, control()), append(CONTENT, MORE)]);
    let mut window = TestWindow::new(app, ops).unwrap();
    let top = |window: &mut TestWindow| {
        let (node, builds) = window.cached_node(MORE);
        (node.bounds().expect("the control has bounds").y0, builds)
    };
    let (start, built) = top(&mut window);
    window.commit(vec![to(VIEW, 300.0, false)]).unwrap();
    let (moved, builds) = top(&mut window);
    let scale = window
        .cx
        .update(|window, _| f64::from(window.scale_factor()));
    assert!(
        (start - moved - 300.0 * scale).abs() < 0.01,
        "{start} to {moved}"
    );
    assert!(builds > built);
    // Where it already is, nothing changes and nothing is built.
    window.commit(vec![to(VIEW, 300.0, false)]).unwrap();
    assert_eq!(top(&mut window), (moved, builds));
}

#[gpui::test]
fn a_commit_and_a_frame_without_a_request_do_no_work_for_the_views(app: &mut TestAppContext) {
    let mut ops = Vec::new();
    for index in 0..200 {
        ops.extend(scrolled(0, MORE + 2 * index, MORE + 2 * index + 1));
    }
    let mut window = TestWindow::new(app, ops).unwrap();
    let idle =
        |window: &mut TestWindow| window.read(|surface| surface.renderer.scroll_requests_idle());
    assert!(idle(&mut window), "no request, so no clock was read");
    let before = window.counters();
    window
        .commit(vec![resize(MORE + 1, 100.0, 900.0), hide(MORE + 2, true)])
        .unwrap();
    window.draw();
    assert_eq!((window.counters() - before).scroll_requests, 0);
    assert!(idle(&mut window));

    // One request costs itself, its View, the root, and no other View.
    let before = window.counters();
    window.commit(vec![to(MORE, 10.0, false)]).unwrap();
    assert_eq!((window.counters() - before).scroll_requests, 3);
    let before = window.counters();
    window.draw();
    assert_eq!((window.counters() - before).scroll_requests, 0);
    assert!(idle(&mut window));
}
