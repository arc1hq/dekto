//! `stick_to_end` (CTL-1): which movements make a View follow its end and which stop it, in
//! the frame that draws the change. `at_end` covers the event, `model` both at random.
use super::super::windows::{SECOND, spec};
use super::*;
use dekto_core::{EstimatedItemExtent, IndexTarget, ItemExtent, ListConfig, ListExtent, ViewPatch};

/// [`scrolled`] with the View declaring `stick_to_end`.
pub(super) fn sticky(parent: u64, node: u64, content: u64) -> Vec<Op> {
    let mut ops = scrolled(parent, node, content);
    ops.push(stick(node, true));
    // A patch in the batch that creates the View is part of its creation.
    ops
}

pub(super) fn stick(node: u64, declares: bool) -> Op {
    patch(
        node,
        PropsPatch {
            view: ViewPatch {
                stick_to_end: Patch::Set(declares),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// A window whose only View follows its end, 900 points from its start.
fn following(app: &mut TestAppContext) -> TestWindow {
    TestWindow::new(app, sticky(0, VIEW, CONTENT)).unwrap()
}

/// Gives the content of [`VIEW`] `height` points.
pub(super) fn grow(window: &mut TestWindow, height: f64) {
    window.commit(vec![resize(CONTENT, 100.0, height)]).unwrap();
}

/// The wheel over [`VIEW`]: a positive `delta` goes towards its start.
pub(super) fn wheel(window: &mut TestWindow, delta: f32) {
    let inside = window.bounds(VIEW).unwrap().center();
    window.wheel(inside, delta);
}

#[gpui::test]
fn it_opens_at_its_end_and_each_change_is_drawn_there_at_once(app: &mut TestAppContext) {
    const WIDE: u64 = MORE;
    let mut ops = sticky(0, VIEW, CONTENT);
    ops.extend([
        view(WIDE, scroller(Scroll::Horizontal)),
        stick(WIDE, true),
        append(0, WIDE),
        view(WIDE + 1, styled(fixed(400.0, 100.0))),
        append(WIDE, WIDE + 1),
    ]);
    let mut window = TestWindow::open(app);
    let mut frames = window.frames();
    let mut drawn = |window: &mut TestWindow, ops: Vec<Op>, end: f32, wide_end: f32| {
        window.commit(ops).unwrap();
        frames += 1;
        assert_eq!(window.frames(), frames, "one frame draws the commit");
        assert_at(window, VIEW, end);
        assert_eq!(offsets(window, WIDE), Some((wide_end, 0.0)));
        let content = window.bounds(CONTENT).unwrap();
        let viewport = window.bounds(VIEW).unwrap();
        let gap = f32::from(viewport.bottom() - content.bottom());
        assert!(gap >= 0.0 && (end <= 0.0 || gap <= 0.0), "{gap} below");
    };
    drawn(&mut window, ops, 900.0, 300.0);
    // Both contents grow.
    let wider = resize(WIDE + 1, 700.0, 100.0);
    let grown = vec![resize(CONTENT, 100.0, 1_300.0), wider];
    drawn(&mut window, grown, 1_200.0, 600.0);
    // The viewport shrinks, as beside a taller composer, then grows.
    drawn(&mut window, vec![resize(VIEW, 100.0, 60.0)], 1_240.0, 600.0);
    drawn(
        &mut window,
        vec![resize(VIEW, 100.0, 250.0)],
        1_050.0,
        600.0,
    );
    // Content that fits has its start and its end in view.
    drawn(&mut window, vec![resize(CONTENT, 100.0, 80.0)], 0.0, 600.0);
    drawn(
        &mut window,
        vec![resize(CONTENT, 100.0, 450.0)],
        200.0,
        600.0,
    );
    assert_eq!(window.step(16), 0, "following asks for no frame");
}

#[gpui::test]
fn the_smallest_movement_towards_the_start_stops_it_for_good(app: &mut TestAppContext) {
    let mut window = following(app);
    let mut height = 1_000.0;
    let mut expected = 900.0;
    // A slow trackpad, while text streams in: each step is far within a point of the end.
    for _ in 0..12 {
        wheel(&mut window, 0.125);
        expected -= 0.125;
        assert_eq!(offsets(&mut window, VIEW), Some((0.0, expected)));
        window.draw();
        assert_eq!(offsets(&mut window, VIEW), Some((0.0, expected)));
        height += 7.0;
        grow(&mut window, height);
        assert_eq!(offsets(&mut window, VIEW), Some((0.0, expected)));
    }
}

#[gpui::test]
fn text_that_streams_in_leaves_a_reader_exactly_where_they_are(app: &mut TestAppContext) {
    const PARAGRAPH: u64 = MORE;
    const RUN: u64 = MORE + 1;
    let mut ops = sticky(0, VIEW, CONTENT);
    ops.extend([
        patch(
            CONTENT,
            PropsPatch {
                style: Patch::Set(
                    Style {
                        shrink: Some(NonNegative::ZERO),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        ),
        text(PARAGRAPH, Props::default()),
        raw(RUN, "hello"),
        append(PARAGRAPH, RUN),
        append(CONTENT, PARAGRAPH),
    ]);
    let mut window = TestWindow::new(app, ops).unwrap();
    let mut message = String::from("hello");
    let mut stream = |window: &mut TestWindow, commits: usize| {
        for _ in 0..commits {
            message.push_str(" and more words");
            let text = message.clone();
            window.commit(vec![Op::Text { id: id(RUN), text }]).unwrap();
        }
    };
    stream(&mut window, 60);
    let (_, end) = offsets(&mut window, VIEW).unwrap();
    assert!(end > 300.0, "the text overflows: {end}");
    let bottom = |window: &mut TestWindow, node| window.bounds(node).unwrap().bottom();
    assert_eq!(bottom(&mut window, PARAGRAPH), bottom(&mut window, VIEW));

    wheel(&mut window, 120.5);
    let reading = offsets(&mut window, VIEW).unwrap();
    let top = window.bounds(PARAGRAPH).unwrap().top();
    stream(&mut window, 60);
    assert_eq!(offsets(&mut window, VIEW), Some(reading));
    assert_eq!(window.bounds(PARAGRAPH).unwrap().top(), top);
    assert!(bottom(&mut window, PARAGRAPH) > bottom(&mut window, VIEW));
}

#[gpui::test]
fn a_movement_to_within_a_point_of_the_end_resumes_it(app: &mut TestAppContext) {
    let mut window = following(app);
    wheel(&mut window, 50.0);
    // Two points short, the View stays where it was put.
    wheel(&mut window, -48.0);
    grow(&mut window, 1_001.0);
    assert_at(&mut window, VIEW, 898.0);
    // Three points to go. The last one is native's.
    wheel(&mut window, -2.0);
    assert_at(&mut window, VIEW, 901.0);
    grow(&mut window, 1_400.0);
    assert_at(&mut window, VIEW, 1_300.0);

    // A clamp is no movement: the View lands on its end and still does not follow it.
    wheel(&mut window, 100.0);
    grow(&mut window, 1_100.0);
    assert_at(&mut window, VIEW, 1_000.0);
    grow(&mut window, 1_200.0);
    assert_at(&mut window, VIEW, 1_000.0);
}

#[gpui::test]
fn scroll_to_end_resumes_it_also_where_the_view_is_at_its_end(app: &mut TestAppContext) {
    let mut window = following(app);
    for animated in [false, true] {
        grow(&mut window, 1_000.0);
        wheel(&mut window, 300.0);
        window.commit(vec![to_end(VIEW, animated)]).unwrap();
        window.step(250);
        assert_at(&mut window, VIEW, 900.0);
        grow(&mut window, 1_100.0);
        assert_at(&mut window, VIEW, 1_000.0);

        // Put on its end by a clamp, it does not follow until it is asked to.
        wheel(&mut window, 100.0);
        grow(&mut window, 950.0);
        assert_at(&mut window, VIEW, 850.0);
        window.commit(vec![to_end(VIEW, animated)]).unwrap();
        assert_at_rest(&mut window);
        grow(&mut window, 1_100.0);
        assert_at(&mut window, VIEW, 1_000.0);
    }
}

#[gpui::test]
fn scroll_to_resumes_or_stops_it_by_where_it_lands(app: &mut TestAppContext) {
    let mut window = following(app);
    for animated in [false, true] {
        // From a View that follows, and from one that does not.
        for (offset, lands, then) in [
            (400.0, 400.0, 400.0),
            (898.5, 898.5, 898.5),
            (899.5, 900.0, 1_000.0),
            (300.0, 300.0, 300.0),
            (5_000.0, 900.0, 1_000.0),
        ] {
            window.commit(vec![to(VIEW, offset, animated)]).unwrap();
            window.step(250);
            assert_at(&mut window, VIEW, lands);
            grow(&mut window, 1_100.0);
            assert_at(&mut window, VIEW, then);
            grow(&mut window, 1_000.0);
        }
    }
}

#[gpui::test]
fn accessibility_moves_along_to_the_end(app: &mut TestAppContext) {
    let mut ops = sticky(0, VIEW, CONTENT);
    ops.extend([view(MORE, control()), append(CONTENT, MORE)]);
    let mut window = TestWindow::new(app, ops).unwrap();
    let scale = window
        .cx
        .update(|window, _| f64::from(window.scale_factor()));
    let top = |window: &mut TestWindow| {
        let (node, _) = window.cached_node(MORE);
        node.bounds().expect("the control has bounds").y0 / scale
    };
    wheel(&mut window, 0.5);
    let short = top(&mut window);
    // The View is there already, so what moves it is only that it follows its end again.
    window.commit(vec![to(VIEW, 899.5, false)]).unwrap();
    assert_at(&mut window, VIEW, 900.0);
    let moved = short - top(&mut window);
    assert!((moved - 0.5).abs() < 0.01, "{moved}");

    // It follows its end on the way there too, and the last step still counts as one.
    let end = top(&mut window);
    window.commit(vec![to(VIEW, 0.0, false)]).unwrap();
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    for milliseconds in [100.0, 250.0] {
        window.step(if milliseconds < 250.0 { 100 } else { 150 });
        let left = f64::from(900.0 * (1.0 - travelled(milliseconds)));
        let short = top(&mut window) - end;
        // Painted boxes are on whole pixels.
        assert!((short - left).abs() <= 0.5, "{short}, not {left}");
    }
}

#[gpui::test]
fn it_does_not_pull_while_a_request_travels(app: &mut TestAppContext) {
    let mut window = following(app);
    window.commit(vec![to(VIEW, 100.0, true)]).unwrap();
    let mut height = 1_000.0;
    for milliseconds in [50.0, 100.0, 150.0, 200.0, 250.0] {
        window.step(50);
        height += 100.0;
        grow(&mut window, height);
        assert_at(&mut window, VIEW, 900.0 - 800.0 * travelled(milliseconds));
    }
    grow(&mut window, 2_000.0);
    assert_at(&mut window, VIEW, 100.0);

    // One to the end follows that itself, and from where it lands the View does.
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    window.step(50);
    grow(&mut window, 2_200.0);
    assert_at(&mut window, VIEW, 100.0 + 2_000.0 * travelled(50.0));
    window.step(200);
    assert_at(&mut window, VIEW, 2_100.0);
    grow(&mut window, 2_300.0);
    assert_at(&mut window, VIEW, 2_200.0);
}

#[gpui::test]
fn a_request_to_the_end_beside_new_content_finds_the_view_there(app: &mut TestAppContext) {
    let mut window = following(app);
    window
        .commit(vec![resize(CONTENT, 100.0, 1_300.0), to_end(VIEW, true)])
        .unwrap();
    assert_at(&mut window, VIEW, 1_200.0);
    assert_at_rest(&mut window);
}

#[gpui::test]
fn a_travel_that_never_lands_leaves_what_it_was_asked_for(app: &mut TestAppContext) {
    let mut window = following(app);
    let start = |window: &mut TestWindow| {
        window
            .commit(vec![to(VIEW, 0.0, false), hide(VIEW, false)])
            .unwrap();
        window.commit(vec![to_end(VIEW, true)]).unwrap();
        window.step(50);
        assert_at(window, VIEW, 900.0 * travelled(50.0));
    };
    let at = 900.0 * travelled(50.0);

    // The person decides, also when they go the same way but not all of it.
    for delta in [30.0, -30.0] {
        start(&mut window);
        wheel(&mut window, delta);
        assert_at(&mut window, VIEW, at - delta);
        window.draw();
        assert_at(&mut window, VIEW, at - delta);
    }
    start(&mut window);
    wheel(&mut window, -5_000.0);
    grow(&mut window, 1_100.0);
    assert_at(&mut window, VIEW, 1_000.0);
    grow(&mut window, 1_000.0);

    // Hiding drops the travel. Asked for its end, the View shows again there.
    start(&mut window);
    window.commit(vec![hide(VIEW, true)]).unwrap();
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, 900.0);

    // Asked for another place, it stays where the travel left it.
    window.commit(vec![to(VIEW, 100.0, true)]).unwrap();
    window.step(50);
    window.commit(vec![hide(VIEW, true)]).unwrap();
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, 900.0 - 800.0 * travelled(50.0));
}

#[gpui::test]
fn a_reveal_towards_the_start_stops_it_and_one_to_the_end_resumes_it(app: &mut TestAppContext) {
    const NEAR: u64 = MORE;
    const GAP: u64 = MORE + 1;
    const LAST: u64 = MORE + 2;
    let focusable = || Props {
        focusable: true.into(),
        ..styled(fixed(100.0, 20.0))
    };
    let mut ops = sticky(0, VIEW, CONTENT);
    ops.extend([
        view(NEAR, focusable()),
        append(CONTENT, NEAR),
        view(GAP, styled(fixed(100.0, 960.0))),
        append(CONTENT, GAP),
        view(LAST, focusable()),
        append(CONTENT, LAST),
    ]);
    let mut window = TestWindow::new(app, ops).unwrap();

    // In view already, it moves nothing and the View goes on following.
    window.commit(vec![focus(LAST, true)]).unwrap();
    grow(&mut window, 1_050.0);
    assert_at(&mut window, VIEW, 950.0);
    grow(&mut window, 1_000.0);

    // The same commit adds content: the reveal starts from the new end, and wins.
    window
        .commit(vec![resize(CONTENT, 100.0, 1_100.0), focus(NEAR, true)])
        .unwrap();
    assert_at(&mut window, VIEW, 0.0);
    grow(&mut window, 1_000.0);
    assert_at(&mut window, VIEW, 0.0);

    window.commit(vec![focus(LAST, true)]).unwrap();
    assert_at(&mut window, VIEW, 900.0);
    grow(&mut window, 1_100.0);
    assert_at(&mut window, VIEW, 1_000.0);
}

#[gpui::test]
fn a_hidden_view_keeps_the_rule_it_had(app: &mut TestAppContext) {
    let mut window = following(app);
    window
        .commit(vec![hide(VIEW, true), resize(CONTENT, 100.0, 1_300.0)])
        .unwrap();
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, 1_200.0);

    wheel(&mut window, 200.0);
    window
        .commit(vec![hide(VIEW, true), resize(CONTENT, 100.0, 1_500.0)])
        .unwrap();
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, 1_000.0);
    grow(&mut window, 1_600.0);
    assert_at(&mut window, VIEW, 1_000.0);
}

#[gpui::test]
fn a_view_that_a_layout_leaves_at_its_end_does_not_follow(app: &mut TestAppContext) {
    let mut window = following(app);
    wheel(&mut window, 300.0);
    grow(&mut window, 500.0);
    assert_at(&mut window, VIEW, 400.0);
    // Pushing on there moves nothing, and no other declaration makes it look again.
    wheel(&mut window, -50.0);
    window
        .commit(vec![super::at_end::watch(VIEW, true)])
        .unwrap();
    grow(&mut window, 700.0);
    assert_at(&mut window, VIEW, 400.0);
    wheel(&mut window, -5_000.0);
    grow(&mut window, 800.0);
    assert_at(&mut window, VIEW, 700.0);

    // Nor does turning to an axis where it is at both ends.
    wheel(&mut window, 300.0);
    window
        .commit(vec![scroll_along(VIEW, Scroll::Horizontal)])
        .unwrap();
    window.commit(vec![resize(CONTENT, 600.0, 800.0)]).unwrap();
    assert_eq!(offsets(&mut window, VIEW), Some((0.0, 0.0)));
}

#[gpui::test]
fn the_prop_may_come_later_and_go_again(app: &mut TestAppContext) {
    let mut window = opened(app);
    // Away from its end the View is left alone.
    window.commit(vec![stick(VIEW, true)]).unwrap();
    assert_at(&mut window, VIEW, 0.0);
    grow(&mut window, 1_100.0);
    assert_at(&mut window, VIEW, 0.0);

    // Removed, the offset stays and new content does not move it.
    window.commit(vec![to_end(VIEW, false)]).unwrap();
    window.commit(vec![stick(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, 1_000.0);
    grow(&mut window, 1_200.0);
    assert_at(&mut window, VIEW, 1_000.0);

    // At its end as last drawn, it follows what the same commit adds.
    window.commit(vec![to(VIEW, 1_099.5, false)]).unwrap();
    assert_at(&mut window, VIEW, 1_099.5);
    window
        .commit(vec![resize(CONTENT, 100.0, 1_500.0), stick(VIEW, true)])
        .unwrap();
    assert_at(&mut window, VIEW, 1_400.0);
    // Set to what it is, it changes nothing.
    wheel(&mut window, 0.5);
    window
        .commit(vec![stick(VIEW, true), resize(CONTENT, 100.0, 1_600.0)])
        .unwrap();
    assert_at(&mut window, VIEW, 1_399.5);
}

#[gpui::test]
fn it_needs_exactly_one_axis_and_keeps_its_flag_from_one_to_the_other(app: &mut TestAppContext) {
    let mut window = following(app);
    window
        .commit(vec![
            resize(CONTENT, 600.0, 1_000.0),
            scroll_along(VIEW, Scroll::Horizontal),
        ])
        .unwrap();
    assert_eq!(offsets(&mut window, VIEW), Some((500.0, 0.0)));

    // Two axes have no end. The offset stays, and one axis is judged by where it is.
    window
        .commit(vec![scroll_along(VIEW, Scroll::Both)])
        .unwrap();
    window
        .commit(vec![resize(CONTENT, 800.0, 1_200.0)])
        .unwrap();
    assert_eq!(offsets(&mut window, VIEW), Some((500.0, 0.0)));
    window
        .commit(vec![
            scroll_along(VIEW, Scroll::Vertical),
            resize(CONTENT, 800.0, 1_300.0),
        ])
        .unwrap();
    assert_at(&mut window, VIEW, 0.0);

    // As a list it has no effect, and the View that comes back is a new one.
    let turn = |config, scroll| {
        patch(
            VIEW,
            PropsPatch {
                list: Some(Box::new(config)),
                scroll,
                ..PropsPatch::default()
            },
        )
    };
    window
        .commit(vec![turn(Patch::Set(list()), Patch::Reset)])
        .unwrap();
    assert_at(&mut window, VIEW, 0.0);
    window
        .commit(vec![turn(Patch::Reset, Patch::Set(Scroll::Vertical))])
        .unwrap();
    assert_at(&mut window, VIEW, 1_200.0);
}

#[gpui::test]
fn a_view_inside_another_each_follow_their_own_end(app: &mut TestAppContext) {
    const OUTER: u64 = VIEW - 2;
    let mut ops = vec![
        view(OUTER, scroller(Scroll::Vertical)),
        stick(OUTER, true),
        append(0, OUTER),
        view(OUTER + 1, styled(fixed(100.0, 300.0))),
        append(OUTER, OUTER + 1),
    ];
    ops.extend(sticky(OUTER, VIEW, CONTENT));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_at(&mut window, VIEW, 900.0);
    assert_at(&mut window, OUTER, 300.0);

    // The inner one takes the wheel, so only that stops.
    wheel(&mut window, 10.0);
    window
        .commit(vec![
            resize(CONTENT, 100.0, 1_200.0),
            resize(OUTER + 1, 100.0, 400.0),
        ])
        .unwrap();
    assert_at(&mut window, VIEW, 890.0);
    assert_at(&mut window, OUTER, 400.0);

    // What it cannot take moves the outer one, which stops too.
    window.commit(vec![to(VIEW, 0.0, false)]).unwrap();
    wheel(&mut window, 10.0);
    window
        .commit(vec![
            resize(CONTENT, 100.0, 1_300.0),
            resize(OUTER + 1, 100.0, 500.0),
        ])
        .unwrap();
    assert_at(&mut window, VIEW, 0.0);
    assert_at(&mut window, OUTER, 390.0);
}

/// Where the list at [`MORE`] shows its first row, and its last.
fn show_row(last: bool) -> Op {
    let index = if last { ROWS - 1 } else { 0 };
    let target = IndexTarget::new(u32::try_from(index).unwrap(), 0.0, 0.0).unwrap();
    scroll(MORE, ScrollTarget::Index(target), false)
}

const ROWS: u64 = 60;
const FIRST_ROW: u64 = MORE + 1;

/// A 200-point list at [`MORE`] of 100-point rows, the first of which holds `inner`.
fn in_first_row(inner: Vec<Op>) -> Vec<Op> {
    let config = ListConfig {
        extent: ListExtent::Fixed(ItemExtent::new(100.0).unwrap()),
        ..list()
    };
    let mut ops = vec![
        view(
            MORE,
            Props {
                list: Some(Box::new(config)),
                ..styled(fixed(100.0, 200.0))
            },
        ),
        append(0, MORE),
    ];
    for row in FIRST_ROW..FIRST_ROW + ROWS {
        ops.extend([view(row, styled(fixed(100.0, 100.0))), append(MORE, row)]);
    }
    // Identifiers rise in creation order.
    ops.splice(0..0, inner);
    ops.push(append(FIRST_ROW, VIEW));
    ops
}

/// [`sticky`] or [`scrolled`] at [`VIEW`], not attached yet.
fn detached(mut ops: Vec<Op>) -> Vec<Op> {
    ops.remove(1);
    ops
}

#[gpui::test]
fn a_view_in_a_list_row_keeps_the_rule_while_its_row_is_away(app: &mut TestAppContext) {
    let ops = in_first_row(detached(sticky(0, VIEW, CONTENT)));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_at(&mut window, VIEW, 900.0);
    let away_and_back = |window: &mut TestWindow, height| {
        window.commit(vec![show_row(true)]).unwrap();
        assert_eq!(offsets(window, VIEW), None, "no row, no scroll state");
        grow(window, height);
        window.commit(vec![show_row(false)]).unwrap();
    };
    away_and_back(&mut window, 1_200.0);
    assert_at(&mut window, VIEW, 1_100.0);

    // At its start it has no offset to keep, only that it does not follow.
    for start in [300.0, 0.0] {
        window.commit(vec![to(VIEW, start, false)]).unwrap();
        away_and_back(&mut window, 1_400.0);
        assert_at(&mut window, VIEW, crate::style::number(start));
        grow(&mut window, 1_500.0);
        assert_at(&mut window, VIEW, crate::style::number(start));
    }
}

#[gpui::test]
fn a_row_that_gets_the_prop_while_it_is_away_is_judged_when_it_shows(app: &mut TestAppContext) {
    let ops = in_first_row(detached(scrolled(0, VIEW, CONTENT)));
    let mut window = TestWindow::new(app, ops).unwrap();
    for (offset, follows) in [(0.0, false), (900.0, true)] {
        window
            .commit(vec![stick(VIEW, false), to(VIEW, offset, false)])
            .unwrap();
        window.commit(vec![show_row(true)]).unwrap();
        window.commit(vec![stick(VIEW, true)]).unwrap();
        window.commit(vec![show_row(false)]).unwrap();
        assert_at(&mut window, VIEW, crate::style::number(offset));
        grow(&mut window, 1_200.0);
        assert_at(&mut window, VIEW, if follows { 1_100.0 } else { 0.0 });
        grow(&mut window, 1_000.0);
    }
}

#[gpui::test]
fn a_list_that_gets_the_prop_while_it_is_away_is_judged_by_its_measured_rows(
    app: &mut TestAppContext,
) {
    let settle = |window: &mut TestWindow| while window.step(0) > 0 {};
    let declared = |sticks| ListConfig {
        extent: ListExtent::Estimated(EstimatedItemExtent::new(1_000.0).unwrap()),
        stick_to_end: sticks,
        ..list()
    };
    let row = |index: u64| CONTENT + index;
    let mut inner = vec![view(
        VIEW,
        Props {
            list: Some(Box::new(declared(false))),
            ..styled(fixed(100.0, 100.0))
        },
    )];
    for index in 0..5 {
        let content = styled(fixed(100.0, 100.0));
        inner.extend([view(row(index), content), append(VIEW, row(index))]);
    }
    let mut window = TestWindow::new(app, in_first_row(inner)).unwrap();
    settle(&mut window);
    window
        .commit(vec![scroll(VIEW, ScrollTarget::End, false)])
        .unwrap();
    settle(&mut window);
    window.commit(vec![show_row(true)]).unwrap();
    // A row of 50 points that is taken to have 1,000 replaces the one that it ended at.
    let gets_the_prop = PropsPatch {
        list: Some(Box::new(Patch::Set(declared(true)))),
        ..PropsPatch::default()
    };
    let new = row(5) + 1_000;
    window
        .commit(vec![
            patch(VIEW, gets_the_prop),
            remove(VIEW, row(4)),
            view(new, styled(fixed(100.0, 50.0))),
            append(VIEW, new),
        ])
        .unwrap();
    window.commit(vec![show_row(false)]).unwrap();
    settle(&mut window);
    let end = |window: &mut TestWindow| {
        window.read(|surface| {
            let renderer = &surface.renderer;
            let offset = renderer.logical_scroll_offset(id(VIEW)).map(|at| at.y);
            (offset, renderer.list_end(id(VIEW)))
        })
    };
    assert_eq!(end(&mut window), (Some(350.0), Some((true, true))));
    window.commit(vec![resize(new, 100.0, 80.0)]).unwrap();
    settle(&mut window);
    assert_eq!(end(&mut window), (Some(380.0), Some((true, true))));
}

#[gpui::test]
fn each_window_keeps_its_own_views_at_their_end(app: &mut TestAppContext) {
    const BESIDE: u64 = MORE;
    let mut ops = sticky(0, VIEW, CONTENT);
    ops.push(Op::OpenWindow {
        root: id(SECOND),
        window: spec(),
    });
    ops.extend(sticky(SECOND, BESIDE, BESIDE + 1));
    let mut main = TestWindow::new(app, ops).unwrap();
    let mut beside = main.beside(SECOND);
    beside.draw();
    assert_at(&mut beside, BESIDE, 900.0);
    main.commit(vec![resize(BESIDE + 1, 100.0, 1_200.0)])
        .unwrap();
    beside.draw();
    assert_at(&mut beside, BESIDE, 1_100.0);
    assert_at(&mut main, VIEW, 900.0);

    // A View that changes windows is a new one there, at its end.
    main.commit(vec![
        remove(SECOND, BESIDE),
        append(0, BESIDE),
        resize(BESIDE + 1, 100.0, 1_000.0),
    ])
    .unwrap();
    assert_at(&mut main, BESIDE, 900.0);
    main.commit(vec![resize(BESIDE + 1, 100.0, 1_100.0)])
        .unwrap();
    assert_at(&mut main, BESIDE, 1_000.0);
}
