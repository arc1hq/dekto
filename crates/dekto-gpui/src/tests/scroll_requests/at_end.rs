//! `at_end_change` (CTL-1): one event per crossing of the end, judged once per frame after
//! everything that moves the View, and what JS is told again.
use super::super::windows::{SECOND, spec};
use super::stick::{grow, stick, wheel};
use super::*;
use dekto_core::{
    EventKind, ListConfig, ListRowsRequest, ListRun, ListSplice, SelectionConfig,
    SelectionHighlight, SelectionMode, ViewPatch,
};

pub(super) fn watch(node: u64, declares: bool) -> Op {
    patch(
        node,
        PropsPatch {
            view: ViewPatch {
                at_end_change: Patch::Set(declares),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// [`scrolled`] with the View declaring `at_end_change`.
fn watched(parent: u64, node: u64, content: u64) -> Vec<Op> {
    let mut ops = scrolled(parent, node, content);
    ops.push(watch(node, true));
    ops
}

/// The answers posted since the last call. Panics on any other event.
pub(super) fn answers(window: &TestWindow) -> Vec<(u64, bool)> {
    window
        .take_events()
        .into_iter()
        .map(|event| match event.kind {
            EventKind::AtEndChange { at_end } => (event.node.get(), at_end),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Asserts that the View posted exactly `expected` since the last look, and that frames
/// without a change post nothing.
#[track_caller]
fn assert_answers(window: &mut TestWindow, expected: &[bool]) {
    window.draw();
    window.draw();
    let expected: Vec<_> = expected.iter().map(|&at_end| (VIEW, at_end)).collect();
    assert_eq!(answers(window), expected);
}

#[gpui::test]
fn each_crossing_of_the_last_point_is_one_event(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, watched(0, VIEW, CONTENT)).unwrap();
    // The first answer is news, because the View opens away from its end.
    assert_answers(&mut window, &[false]);
    wheel(&mut window, -300.0);
    wheel(&mut window, -598.0);
    assert_at(&mut window, VIEW, 898.0);
    assert_answers(&mut window, &[]);
    wheel(&mut window, -1.0);
    assert_answers(&mut window, &[true]);
    // Without `stick_to_end` the last point is the person's.
    assert_at(&mut window, VIEW, 899.0);
    wheel(&mut window, -1.0);
    wheel(&mut window, 0.5);
    assert_answers(&mut window, &[]);
    wheel(&mut window, 1.0);
    assert_answers(&mut window, &[false]);

    // Content that grows or shrinks, and a viewport that does, cross it too.
    grow(&mut window, 999.0);
    assert_answers(&mut window, &[true]);
    grow(&mut window, 1_100.0);
    assert_answers(&mut window, &[false]);
    window.commit(vec![resize(VIEW, 100.0, 250.0)]).unwrap();
    assert_answers(&mut window, &[true]);

    // A request that travels posts what it crosses, not its steps.
    window.commit(vec![to(VIEW, 0.0, true)]).unwrap();
    for _ in 0..6 {
        window.step(50);
    }
    assert_answers(&mut window, &[false]);
    window.commit(vec![to_end(VIEW, true)]).unwrap();
    for _ in 0..6 {
        window.step(50);
    }
    assert_answers(&mut window, &[true]);
    // Two crossings in one frame leave the answer as it was.
    window.cx.update(|_, cx| {
        let inside = point(px(10.0), px(10.0));
        window.entity.update(cx, |surface, _| {
            assert!(surface.renderer.scroll(inside, point(px(0.0), px(40.0))));
            assert!(surface.renderer.scroll(inside, point(px(0.0), px(-40.0))));
        });
    });
    assert_answers(&mut window, &[]);
}

#[gpui::test]
fn a_view_that_opens_at_its_end_posts_nothing(app: &mut TestAppContext) {
    const FITS: u64 = MORE;
    const SILENT: u64 = MORE + 10;
    const PLANE: u64 = MORE + 20;
    let mut ops = watched(0, VIEW, CONTENT);
    ops.push(stick(VIEW, true));
    ops.extend(watched(0, FITS, FITS + 1));
    ops.push(resize(FITS + 1, 100.0, 100.5));
    // One that does not ask, and one with two axes.
    ops.extend(scrolled(0, SILENT, SILENT + 1));
    ops.extend(watched(0, PLANE, PLANE + 1));
    ops.push(scroll_along(PLANE, Scroll::Both));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_answers(&mut window, &[]);

    // Moved away, it tells. `stick_to_end` alone asks for no event.
    window
        .commit(vec![
            stick(VIEW, false),
            to(VIEW, 100.0, false),
            stick(SILENT, true),
        ])
        .unwrap();
    assert_answers(&mut window, &[false]);
}

#[gpui::test]
fn answers_of_one_frame_come_in_the_order_of_their_views(app: &mut TestAppContext) {
    let views = (0..6).map(|index| MORE + 2 * index);
    let ops = views.clone().flat_map(|node| watched(0, node, node + 1));
    let window = TestWindow::new(app, ops.collect()).unwrap();
    let expected: Vec<_> = views.map(|node| (node, false)).collect();
    assert_eq!(answers(&window), expected);
}

#[gpui::test]
fn content_that_is_followed_never_posts_a_false_in_between(app: &mut TestAppContext) {
    let mut ops = watched(0, VIEW, CONTENT);
    ops.push(stick(VIEW, true));
    let mut window = TestWindow::new(app, ops).unwrap();
    for height in (1_000..2_000).step_by(50) {
        grow(&mut window, f64::from(height));
    }
    assert_answers(&mut window, &[]);

    // Half a point up stops it, and only the next content takes the end away.
    wheel(&mut window, 0.5);
    assert_answers(&mut window, &[]);
    grow(&mut window, 2_100.0);
    grow(&mut window, 2_200.0);
    assert_answers(&mut window, &[false]);
    window.commit(vec![to_end(VIEW, false)]).unwrap();
    grow(&mut window, 2_300.0);
    assert_answers(&mut window, &[true]);
}

#[gpui::test]
fn a_view_that_does_not_show_is_judged_when_it_does(app: &mut TestAppContext) {
    let mut ops = watched(0, VIEW, CONTENT);
    ops.push(hide(VIEW, true));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_answers(&mut window, &[]);
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_answers(&mut window, &[false]);

    // Along an axis it has not been laid out on, a hidden View would seem to be at its end.
    window
        .commit(vec![
            hide(VIEW, true),
            scroll_along(VIEW, Scroll::Horizontal),
            resize(CONTENT, 500.0, 1_000.0),
        ])
        .unwrap();
    assert_answers(&mut window, &[]);
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_answers(&mut window, &[]);
    assert_eq!(offsets(&mut window, VIEW), Some((0.0, 0.0)));
    window
        .commit(vec![hide(VIEW, true), resize(CONTENT, 50.0, 1_000.0)])
        .unwrap();
    window.commit(vec![hide(VIEW, false)]).unwrap();
    assert_answers(&mut window, &[true]);
}

#[gpui::test]
fn interest_that_comes_again_starts_anew(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, watched(0, VIEW, CONTENT)).unwrap();
    assert_answers(&mut window, &[false]);
    window.commit(vec![watch(VIEW, false)]).unwrap();
    wheel(&mut window, -5_000.0);
    assert_answers(&mut window, &[]);
    // Its new listener starts at true, as the first one did.
    window.commit(vec![watch(VIEW, true)]).unwrap();
    assert_answers(&mut window, &[]);
    wheel(&mut window, 100.0);
    assert_answers(&mut window, &[false]);
    window.commit(vec![watch(VIEW, false)]).unwrap();
    window.commit(vec![watch(VIEW, true)]).unwrap();
    assert_answers(&mut window, &[false]);
}

/// Turns [`VIEW`] into a selectable list, whose one row a bundle must declare with it.
fn turn_selectable() -> Vec<Op> {
    let rows = ListRowsRequest::new(
        id(VIEW),
        1,
        1,
        vec![ListRun { start: 0, count: 1 }].into(),
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 1,
        }]
        .into(),
    );
    vec![turn(Some(true)), Op::ListRows(Box::new(rows.unwrap()))]
}

/// Turns [`VIEW`] into a list, `selectable` or not, or back into a vertical scroller.
fn turn(selectable: Option<bool>) -> Op {
    let (config, scroll) = match selectable {
        None => (Patch::Reset, Patch::Set(Scroll::Vertical)),
        Some(selectable) => {
            let config = ListConfig {
                selection: selectable.then_some(SelectionConfig {
                    mode: SelectionMode::Multiple,
                    allow_empty: true,
                    highlight: SelectionHighlight::Native,
                }),
                ..list()
            };
            (Patch::Set(config), Patch::Reset)
        }
    };
    patch(
        VIEW,
        PropsPatch {
            list: Some(Box::new(config)),
            scroll,
            ..PropsPatch::default()
        },
    )
}

#[gpui::test]
fn an_answer_that_a_retirement_may_have_dropped_is_posted_again(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, watched(0, VIEW, CONTENT)).unwrap();
    let retired = Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = retired.clone();
    window.cx.update(|_, cx| {
        let core = window.entity.read(cx).core.clone();
        core.update(cx, |core, _| {
            core.retired = Box::new(move |nodes| record.borrow_mut().extend(nodes.to_vec()));
        });
    });
    assert_answers(&mut window, &[false]);

    // An ordinary list retires nothing. What JS was told still stands, so it hears nothing
    // while that is true, and hears at once when it is not.
    window.commit(vec![turn(Some(false))]).unwrap();
    window.commit(vec![turn(None)]).unwrap();
    assert_eq!(*retired.borrow(), []);
    assert_answers(&mut window, &[]);
    window.commit(vec![turn(Some(false))]).unwrap();
    window
        .commit(vec![turn(None), to_end(VIEW, false)])
        .unwrap();
    assert_answers(&mut window, &[true]);

    // A list that loses its selection gives up its channel, and all of them go at once.
    for (offset, at_end) in [(900.0, true), (0.0, false), (0.0, false)] {
        window.commit(turn_selectable()).unwrap();
        window.take_events();
        window
            .commit(vec![turn(None), to(VIEW, offset, false)])
            .unwrap();
        assert_eq!(retired.take(), [id(VIEW)]);
        assert_answers(&mut window, &[at_end]);
    }

    // Other Views' answers are not affected, nor is one that never had any.
    window.commit(vec![watch(VIEW, false)]).unwrap();
    window.take_events();
    let mut ops = turn_selectable();
    ops.push(watch(VIEW, true));
    window.commit(ops).unwrap();
    window.take_events();
    window
        .commit(vec![turn(None), to_end(VIEW, false)])
        .unwrap();
    assert_eq!(retired.take().last(), Some(&id(VIEW)));
    assert_answers(&mut window, &[]);
}

#[gpui::test]
fn what_js_was_told_goes_with_a_view_to_another_window_and_ends_with_it(app: &mut TestAppContext) {
    let mut ops = watched(0, VIEW, CONTENT);
    ops.push(Op::OpenWindow {
        root: id(SECOND),
        window: spec(),
    });
    let mut main = TestWindow::new(app, ops).unwrap();
    let mut beside = main.beside(SECOND);
    assert_answers(&mut main, &[false]);
    // JS knows that already.
    main.commit(vec![remove(0, VIEW), append(SECOND, VIEW)])
        .unwrap();
    main.draw();
    assert_answers(&mut beside, &[]);
    main.commit(vec![to_end(VIEW, false)]).unwrap();
    main.draw();
    assert_answers(&mut beside, &[true]);
    // Back at its start in the other window, it has left its end.
    main.commit(vec![remove(SECOND, VIEW), append(0, VIEW)])
        .unwrap();
    beside.draw();
    assert_answers(&mut main, &[false]);
    // And it is at its end in the first frame there, where a new View would say nothing.
    main.commit(vec![
        remove(0, VIEW),
        append(SECOND, VIEW),
        to_end(VIEW, false),
    ])
    .unwrap();
    main.draw();
    assert_answers(&mut beside, &[true]);

    // Destroyed beside the commit that would have changed the answer.
    main.commit(vec![
        remove(SECOND, VIEW),
        remove(VIEW, CONTENT),
        Op::Destroy { id: id(CONTENT) },
        Op::Destroy { id: id(VIEW) },
    ])
    .unwrap();
    main.draw();
    assert_answers(&mut beside, &[]);
}

#[gpui::test]
fn a_blocked_js_side_gets_one_event_per_crossing_and_holds_nothing_up(app: &mut TestAppContext) {
    let mut ops = watched(0, VIEW, CONTENT);
    ops.push(stick(VIEW, true));
    let mut window = TestWindow::new(app, ops).unwrap();
    // A bounded queue nobody drains, posted to without waiting.
    let (sender, receiver) = std::sync::mpsc::sync_channel(3);
    window.cx.update(|_, cx| {
        let core = window.entity.read(cx).core.clone();
        core.update(cx, |core, _| {
            core.event = Rc::new(move |event| {
                let _ = sender.try_send(event);
            });
        });
    });
    for _ in 0..5 {
        // Several frames away from the end, then several back there.
        for delta in [200.0, 50.0, -20.0, -5_000.0, -10.0, -10.0] {
            let frames = window.frames();
            wheel(&mut window, delta);
            window.draw();
            assert!(window.frames() > frames);
        }
        assert_at(&mut window, VIEW, 900.0);
    }
    let kinds: Vec<_> = receiver.try_iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds,
        [false, true, false].map(|at_end| EventKind::AtEndChange { at_end })
    );
}

#[gpui::test]
fn views_that_declare_nothing_about_their_end_are_not_kept(app: &mut TestAppContext) {
    let mut window = opened(app);
    let kept = |window: &mut TestWindow| window.read(|surface| surface.renderer.ends_kept());
    let told = |window: &mut TestWindow| {
        let core = window
            .entity
            .read_with(&window.cx, |surface, _| surface.core.clone());
        core.read_with(&window.cx, |core, _| core.told_ends.views.len())
    };
    assert_eq!((kept(&mut window), told(&mut window)), ((0, 0), 0));
    window
        .commit(vec![stick(VIEW, true), watch(VIEW, true)])
        .unwrap();
    assert_eq!(kept(&mut window), (1, 1));
    // Two axes have no end to follow. What JS was told is kept for when one is back.
    window
        .commit(vec![scroll_along(VIEW, Scroll::Both)])
        .unwrap();
    assert_eq!((kept(&mut window), told(&mut window)), ((0, 1), 1));
    window
        .commit(vec![scroll_along(VIEW, Scroll::Vertical)])
        .unwrap();
    assert_eq!(kept(&mut window), (1, 1));
    window
        .commit(vec![
            remove(0, VIEW),
            remove(VIEW, CONTENT),
            Op::Destroy { id: id(CONTENT) },
            Op::Destroy { id: id(VIEW) },
        ])
        .unwrap();
    assert_eq!((kept(&mut window), told(&mut window)), ((0, 0), 0));
}
