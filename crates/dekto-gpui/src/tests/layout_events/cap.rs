//! A window with more news than one frame posts: the rest follows in order, one frame after
//! the other, and neither input nor the other elements wait for it.
use super::*;
use crate::retained::MAX_LAYOUT_EVENTS_PER_FRAME;

/// The box above all others. Its height moves them.
const LEAD: u64 = MORE;
const FIRST: u64 = LEAD + 1;

/// Batches that put `count` boxes of 100 x 10 points which ask into [`CHILD`], the content
/// of a scroller, below [`LEAD`].
fn column(count: u64) -> Vec<Vec<Op>> {
    let mut mount = scrolled(0, PARENT, CHILD);
    mount.extend([view(LEAD, styled(fixed(100.0, 10.0))), append(CHILD, LEAD)]);
    let mut batches = vec![mount];
    let boxes: Vec<u64> = (FIRST..FIRST + count).collect();
    // Two ops each, and core takes 100,000 in a batch.
    batches.extend(boxes.chunks(50_000).map(|nodes| {
        nodes
            .iter()
            .flat_map(|&node| asking_box(CHILD, node, 100.0, 10.0))
            .collect()
    }));
    batches
}

/// What every box reports below a lead of `height`.
fn below_lead(count: u64, height: u32) -> Vec<(u64, [f64; 4])> {
    (0..u32::try_from(count).unwrap())
        .map(|index| {
            let top = f64::from(height) + 10.0 * f64::from(index);
            (FIRST + u64::from(index), [0.0, top, 100.0, 10.0])
        })
        .collect()
}

const CAP: u64 = MAX_LAYOUT_EVENTS_PER_FRAME as u64;

fn opened(app: &mut TestAppContext, count: u64) -> TestWindow {
    let mut window = TestWindow::open(app);
    for ops in column(count) {
        window.commit(ops).unwrap();
    }
    window
}

/// What is told from now on until no frame is asked for. Panics if that takes more frames
/// than `count` elements need.
fn told_until_rest(window: &mut TestWindow, count: u64) -> Vec<(u64, [f64; 4])> {
    let mut told = frames_of(window);
    for _ in 0..=count.div_ceil(CAP) {
        if window.step(16) == 0 {
            return told;
        }
        told.extend(frames_of(window));
    }
    panic!("frames are still asked for after {} events", told.len());
}

#[gpui::test]
fn a_frame_that_posts_all_it_has_asks_for_no_other(app: &mut TestAppContext) {
    let mut window = opened(app, CAP);
    assert_told(&mut window, &below_lead(CAP, 10));
}

#[gpui::test]
fn one_more_than_a_frame_posts_takes_exactly_one_more_frame(app: &mut TestAppContext) {
    let mut window = opened(app, CAP + 1);
    let mut expected = below_lead(CAP + 1, 10);
    let last = expected.split_off(MAX_LAYOUT_EVENTS_PER_FRAME);
    assert_eq!(frames_of(&window), expected);
    assert_eq!(window.step(16), 1, "one frame is asked for");
    assert_told(&mut window, &last);
}

#[gpui::test]
fn a_hundred_thousand_elements_that_move_are_told_in_order_while_input_works(
    app: &mut TestAppContext,
) {
    // As many as a session can have nodes, less the root, the scroller, its content, the
    // lead and the button.
    const COUNT: u64 = dekto_core::MAX_NODES as u64 - 5;
    const BUTTON: u64 = FIRST + COUNT;
    let mut window = opened(app, COUNT);
    window
        .commit(vec![view(BUTTON, control()), append(0, BUTTON)])
        .unwrap();
    let told = told_until_rest(&mut window, COUNT);
    assert!(told == below_lead(COUNT, 10), "the first frames in order");

    let compared = window.counters().layout_events;
    window.commit(vec![resize(LEAD, 100.0, 25.0)]).unwrap();
    let mut told = frames_of(&window);
    assert_eq!(told.len(), MAX_LAYOUT_EVENTS_PER_FRAME);
    for _ in 0..10 {
        assert!(window.step(16) > 0);
        let news = frames_of(&window);
        assert_eq!(news.len(), MAX_LAYOUT_EVENTS_PER_FRAME);
        told.extend(news);
    }
    // A press and a wheel in between are answered at once.
    window.click((20.0, 110.0));
    let events = window.take_events();
    let presses = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Press));
    assert_eq!(presses.count(), 1);
    told.extend(layout_frames(&events));
    window.wheel((50.0, 50.0), -30.0);
    let scrolled = window.bounds(CHILD).unwrap().origin.y;
    assert_eq!(scrolled, gpui::px(-30.0));
    told.extend(told_until_rest(&mut window, COUNT));
    assert!(told == below_lead(COUNT, 25), "every frame once, in order");
    // The frames that stop at the cap look no further than one element behind it, and the
    // last one looks at all of them again.
    let compared = window.counters().layout_events - compared;
    assert!(compared <= 2 * COUNT + CAP, "{compared} comparisons");
    assert_told(&mut window, &[]);
}

#[gpui::test]
fn elements_that_move_in_every_frame_do_not_starve_the_others(app: &mut TestAppContext) {
    const COUNT: u64 = 2 * CAP + CAP / 2;
    let mut window = opened(app, COUNT);
    told_until_rest(&mut window, COUNT);
    let mut told = std::collections::BTreeSet::new();
    for height in [11.0, 12.0, 13.0] {
        window.commit(vec![resize(LEAD, 100.0, height)]).unwrap();
        let news = frames_of(&window);
        assert_eq!(news.len(), MAX_LAYOUT_EVENTS_PER_FRAME);
        told.extend(news.into_iter().map(|(node, _)| node));
    }
    assert!(told.into_iter().eq(FIRST..FIRST + COUNT));
}

#[gpui::test]
fn an_element_that_goes_while_it_waits_for_its_turn_is_not_told(app: &mut TestAppContext) {
    let mut window = opened(app, 2 * CAP);
    window.take_events();
    // The one the next frame would have started behind, and one that it would have told.
    let (cursor, waiting) = (FIRST + CAP - 1, FIRST + CAP);
    let mut ops = Vec::new();
    for node in [cursor, waiting] {
        ops.extend([remove(CHILD, node), Op::Destroy { id: id(node) }]);
    }
    window.commit(ops).unwrap();
    let told = told_until_rest(&mut window, 2 * CAP);
    // Those behind the two moved up and are told where they are now.
    assert_eq!(told.len() as u64, CAP - 1);
    assert_eq!(
        told[0],
        (
            waiting + 1,
            [
                0.0,
                10.0 * f64::from(u32::try_from(CAP).unwrap()),
                100.0,
                10.0
            ]
        )
    );
    assert_told(&mut window, &[]);
}
