//! Scroll requests and reveals of the focused element: the newer of the two decides, and in
//! one commit the request is the newer.
use super::*;

/// A focusable 100 x 20 element at the start of the content, and one at 600 points.
const NEAR: u64 = MORE;
const GAP: u64 = MORE + 1;
const FAR: u64 = MORE + 2;

/// A View around [`VIEW`] with 100 points before it, so `VIEW` is out of view at first.
const OUTER: u64 = VIEW - 2;
const BEFORE: u64 = VIEW - 1;

fn focusable() -> Props {
    Props {
        focusable: true.into(),
        ..styled(fixed(100.0, 20.0))
    }
}

/// [`VIEW`] in `parent` with [`NEAR`] and [`FAR`] in its content.
fn controls(parent: u64) -> Vec<Op> {
    let mut ops = scrolled(parent, VIEW, CONTENT);
    ops.extend([
        view(NEAR, focusable()),
        append(CONTENT, NEAR),
        view(GAP, styled(fixed(100.0, 580.0))),
        append(CONTENT, GAP),
        view(FAR, focusable()),
        append(CONTENT, FAR),
    ]);
    ops
}

#[gpui::test]
fn the_request_of_a_commit_wins_over_the_reveal_of_the_same_commit(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, controls(0)).unwrap();
    // Alone, the reveal shows the far element at the bottom of the view.
    window.commit(vec![focus(FAR, true)]).unwrap();
    assert_at(&mut window, VIEW, 520.0);

    for animated in [false, true] {
        for request_first in [false, true] {
            window
                .commit(vec![focus(FAR, false), to(VIEW, 100.0, false)])
                .unwrap();
            assert_at(&mut window, VIEW, 100.0);
            let mut ops = vec![focus(FAR, true), to(VIEW, 50.0, animated)];
            if request_first {
                ops.reverse();
            }
            window.commit(ops).unwrap();
            assert_eq!(window.focus_target(), Some(id(FAR)));
            window.step(250);
            assert_at(&mut window, VIEW, 50.0);
            assert_at_rest(&mut window);
        }
    }

    // The next reveal, of the same element, is a newer wish than the request.
    window
        .commit(vec![focus(FAR, false), focus(FAR, true)])
        .unwrap();
    assert_at(&mut window, VIEW, 520.0);
}

#[gpui::test]
fn the_request_of_a_commit_wins_over_focus_of_a_text_field_in_the_view(app: &mut TestAppContext) {
    const FIELD: u64 = FAR + 1;
    let rows = dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None).unwrap();
    for multiline in [None, Some(rows)] {
        let mut ops = controls(0);
        ops.extend([
            Op::Create {
                id: id(FIELD),
                kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                    props: focusable(),
                    multiline,
                    ..dekto_core::TextInputProps::default()
                })),
            },
            append(CONTENT, FIELD),
        ]);
        let mut window = TestWindow::new(app, ops).unwrap();
        window
            .commit(vec![focus(FIELD, true), to(VIEW, 30.0, false)])
            .unwrap();
        assert_eq!(window.focus_target(), Some(id(FIELD)));
        assert_at(&mut window, VIEW, 30.0);
        window.draw();
        assert_at(&mut window, VIEW, 30.0);
        // The same focus alone shows the field.
        window.commit(vec![focus(FIELD, true)]).unwrap();
        assert_at(&mut window, VIEW, 540.0);
    }
}

#[gpui::test]
fn the_request_only_holds_its_own_view(app: &mut TestAppContext) {
    let mut ops = vec![
        view(OUTER, scroller(Scroll::Vertical)),
        append(0, OUTER),
        view(BEFORE, styled(fixed(100.0, 150.0))),
        append(OUTER, BEFORE),
    ];
    ops.extend(controls(OUTER));
    // Room for the outer view to go on past the inner one.
    ops.extend([
        view(FAR + 1, styled(fixed(100.0, 1_000.0))),
        append(OUTER, FAR + 1),
    ]);
    let mut window = TestWindow::new(app, ops).unwrap();
    window
        .commit(vec![focus(FAR, true), to(VIEW, 100.0, false)])
        .unwrap();
    assert_at(&mut window, VIEW, 100.0);
    // As if the element stood at the bottom of the inner view, where a reveal puts it.
    assert_at(&mut window, OUTER, 150.0);

    // A request for the outer view leaves the inner one to the reveal.
    window
        .commit(vec![focus(FAR, false), to(OUTER, 0.0, false)])
        .unwrap();
    window
        .commit(vec![focus(FAR, true), to(OUTER, 10.0, false)])
        .unwrap();
    assert_at(&mut window, VIEW, 520.0);
    assert_at(&mut window, OUTER, 10.0);
}

#[gpui::test]
fn a_later_reveal_that_moves_the_view_ends_its_travel(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, controls(0)).unwrap();
    // By the keyboard, then by a commit.
    for by_key in [true, false] {
        window
            .commit(vec![focus(NEAR, true), to(VIEW, 0.0, false)])
            .unwrap();
        window.commit(vec![to_end(VIEW, true)]).unwrap();
        window.step(25);
        assert_at(&mut window, VIEW, 900.0 * travelled(25.0));
        if by_key {
            window.key("tab");
        } else {
            window.commit(vec![focus(FAR, true)]).unwrap();
        }
        assert_eq!(window.focus_target(), Some(id(FAR)));
        assert_at(&mut window, VIEW, 520.0);
        window.step(50);
        assert_at(&mut window, VIEW, 520.0);
        assert_ended(&mut window);
    }
}

#[gpui::test]
fn a_reveal_of_something_in_view_leaves_the_travel_alone(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, controls(0)).unwrap();
    window.commit(vec![to(VIEW, 560.0, false)]).unwrap();
    window.commit(vec![to(VIEW, 580.0, true)]).unwrap();
    window.step(25);
    window.commit(vec![focus(FAR, true)]).unwrap();
    assert_at(&mut window, VIEW, 560.0 + 20.0 * travelled(25.0));
    window.step(225);
    assert_at(&mut window, VIEW, 580.0);
}

#[gpui::test]
fn the_request_of_a_commit_wins_over_the_first_focus_of_a_modal_it_opens(app: &mut TestAppContext) {
    const MODAL: u64 = VIEW - 3;
    let mut ops = vec![view(MODAL, modal(false)), append(0, MODAL)];
    ops.extend(controls(MODAL));
    // Only the far element can take the modal's first focus.
    ops.push(patch(
        NEAR,
        PropsPatch {
            focusable: Patch::Set(false.into()),
            ..PropsPatch::default()
        },
    ));
    let mut window = TestWindow::new(app, ops).unwrap();
    let show = |open| {
        patch(
            MODAL,
            PropsPatch {
                view: Patch::Set(dekto_core::Layer::Modal(dekto_core::ModalLayer {
                    open,
                    ..dekto_core::ModalLayer::default()
                }))
                .into(),
                ..PropsPatch::default()
            },
        )
    };
    window
        .commit(vec![show(true), to(VIEW, 30.0, false)])
        .unwrap();
    assert_eq!(window.focus_target(), Some(id(FAR)));
    assert_at(&mut window, VIEW, 30.0);
}
