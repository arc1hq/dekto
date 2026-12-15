//! Layouts that change without a commit: a margin that moves, the window's size and a
//! divider that is dragged.
use super::super::animation::{moving, restyle};
use super::*;
use gpui::{Pixels, px, size};

/// A moving box of 40 points with `left` as its margin, and one beside it that asks too.
fn beside_a_margin(left: f64) -> Vec<Op> {
    let row = Style {
        direction: Some(dekto_core::Direction::Row),
        ..fixed(300.0, 100.0)
    };
    let mut ops = vec![
        view(PARENT, styled(row)),
        append(0, PARENT),
        view(CHILD, asking(styled(moving([0.0, 0.0, 0.0, left])))),
        append(PARENT, CHILD),
    ];
    ops.extend(asking_box(PARENT, MORE, 40.0, 40.0));
    ops
}

fn move_to(left: f64) -> Op {
    restyle(CHILD, moving([0.0, 0.0, 0.0, left]))
}

/// What both boxes report with the margin at `left`.
fn at(left: f64) -> [(u64, [f64; 4]); 2] {
    [
        (CHILD, [left, 0.0, 40.0, 40.0]),
        (MORE, [left + 40.0, 0.0, 40.0, 40.0]),
    ]
}

fn drawn_at(window: &mut TestWindow) -> Pixels {
    window.bounds(CHILD).unwrap().origin.x
}

#[gpui::test]
fn a_layout_transition_is_told_once_where_it_ends(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, beside_a_margin(0.0)).unwrap();
    assert_told(&mut window, &at(0.0));
    window.commit(vec![move_to(60.0)]).unwrap();
    for left in [px(20.0), px(40.0)] {
        assert!(window.step(50) > 0);
        assert_eq!(drawn_at(&mut window), left);
        assert_eq!(frames_of(&window), []);
    }
    // It holds every element of the window, and what a commit changes meanwhile comes with
    // the last frame too.
    window.commit(vec![resize(MORE, 45.0, 40.0)]).unwrap();
    assert_eq!(frames_of(&window), []);
    assert!(window.step(50) > 0);
    assert_eq!(drawn_at(&mut window), px(60.0));
    let [child, (more, frame)] = at(60.0);
    let last = [frame[0], frame[1], 45.0, frame[3]];
    assert_told(&mut window, &[child, (more, last)]);
}

#[gpui::test]
fn a_transition_that_a_commit_ends_is_told_then(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, beside_a_margin(0.0)).unwrap();
    window.commit(vec![move_to(60.0)]).unwrap();
    window.step(50);
    window.take_events();
    let instant = Style {
        transition_duration: None,
        ..moving([0.0, 0.0, 0.0, 30.0])
    };
    window.commit(vec![restyle(CHILD, instant)]).unwrap();
    assert_eq!(drawn_at(&mut window), px(30.0));
    assert_eq!(frames_of(&window), at(30.0));
    window.step(16);
    assert_told(&mut window, &[]);

    // One that comes back to where it started has nothing to tell.
    window.commit(vec![move_to(60.0)]).unwrap();
    window.step(50);
    window.commit(vec![move_to(30.0)]).unwrap();
    window.step(150);
    window.step(16);
    assert_eq!(drawn_at(&mut window), px(30.0));
    assert_told(&mut window, &[]);
}

#[gpui::test]
fn a_transition_that_is_scrolled_out_of_sight_is_told_where_it_would_have_ended(
    app: &mut TestAppContext,
) {
    // Halfway, and before the layout has moved at all.
    for drawn in [true, false] {
        let mut ops = scrolled(0, PARENT, CHILD);
        ops.extend([
            view(MORE, asking(styled(moving([0.0; 4])))),
            append(CHILD, MORE),
        ]);
        let mut window = TestWindow::new(app, ops).unwrap();
        assert_told(&mut window, &[(MORE, [0.0, 0.0, 40.0, 40.0])]);
        window
            .commit(vec![restyle(MORE, moving([0.0, 0.0, 0.0, 60.0]))])
            .unwrap();
        if drawn {
            window.step(50);
            assert_eq!(window.painted(MORE).unwrap().origin.x, px(20.0));
        }
        // The frame that does not draw it ends its motion, and the next one has its target.
        window.wheel((50.0, 50.0), -500.0);
        assert_eq!(window.painted(MORE), None);
        assert_eq!(frames_of(&window), []);
        assert!(window.step(16) > 0);
        assert_eq!(frames_of(&window), [(MORE, [60.0, 0.0, 40.0, 40.0])]);
        window.step(16);
        assert_told(&mut window, &[]);
    }
}

#[gpui::test]
fn a_paint_transition_holds_nothing(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, beside_a_margin(0.0)).unwrap();
    window.take_events();
    let recoloured = Style {
        background: Some([0, 0, 255, 255].into()),
        ..moving([0.0; 4])
    };
    window.commit(vec![restyle(CHILD, recoloured)]).unwrap();
    assert!(window.step(50) > 0);
    window.commit(vec![resize(MORE, 45.0, 40.0)]).unwrap();
    assert_eq!(frames_of(&window), [(MORE, [40.0, 0.0, 45.0, 40.0])]);
}

#[gpui::test]
fn a_window_that_is_resized_tells_what_follows_its_size(app: &mut TestAppContext) {
    let half = Style {
        width: Some(Length::Percent(NonNegative::new(50.0).unwrap())),
        height: Some(points(30.0)),
        ..Style::default()
    };
    let mut window = TestWindow::open_sized(app, size(px(400.0), px(300.0)));
    let mut ops = vec![view(PARENT, asking(styled(half))), append(0, PARENT)];
    ops.extend(asking_box(0, CHILD, 40.0, 40.0));
    window.commit(ops).unwrap();
    assert_told(
        &mut window,
        &[
            (PARENT, [0.0, 0.0, 200.0, 30.0]),
            (CHILD, [0.0, 30.0, 40.0, 40.0]),
        ],
    );
    for width in [401.0, 500.0] {
        window.cx.simulate_resize(size(px(width), px(300.0)));
        let frame = [0.0, 0.0, f64::from(width) / 2.0, 30.0];
        assert_eq!(frames_of(&window), [(PARENT, frame)]);
    }
    window.cx.simulate_resize(size(px(500.0), px(200.0)));
    assert_told(&mut window, &[]);
}

#[gpui::test]
fn a_divider_that_is_dragged_tells_the_panes_in_each_frame(app: &mut TestAppContext) {
    const PANE: u64 = SPLIT + 1;
    let mut ops = mount(
        split(dekto_core::Direction::Row, 301.0, 100.0),
        vec![plain(100.0), plain(200.0)],
    );
    ops.extend([observe(PANE, true), observe(PANE + 1, true)]);
    let mut window = TestWindow::new(app, ops).unwrap();
    let panes = |first: f64| {
        [
            (PANE, [0.0, 0.0, first, 100.0]),
            (PANE + 1, [first + 1.0, 0.0, 300.0 - first, 100.0]),
        ]
    };
    assert_eq!(layout_frames(&window.take_events()), panes(100.0));
    window.press((100.5, 50.0));
    for first in [120.0_f32, 150.0] {
        window.drag((first + 0.5, 50.0));
        assert_eq!(layout_frames(&window.take_events()), panes(first.into()));
    }
    window.release((150.5, 50.0));
    assert_eq!(layout_frames(&window.take_events()), []);
}
