//! Elements that do not show have no frame to tell, and what belongs to a window or a
//! session ends with it.
use super::super::session_support::Stage;
use super::super::windows::{SECOND, spec};
use super::*;
use dekto_core::{
    Layer, ModalLayer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, SheetLayer,
};

const LAYER: u64 = 65_590;
const ANCHOR: u64 = 65_589;

#[gpui::test]
fn a_hidden_element_is_told_what_changed_when_it_shows_again(app: &mut TestAppContext) {
    let mut ops = bordered();
    ops.extend(asking_box(PARENT, CHILD, 50.0, 20.0));
    ops.push(hide(PARENT, true));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_told(&mut window, &[]);
    window.commit(vec![hide(PARENT, false)]).unwrap();
    assert_told(&mut window, &[(CHILD, [12.0, 12.0, 50.0, 20.0])]);

    // Hidden itself or below something hidden, with and without news.
    for node in [PARENT, CHILD] {
        window.commit(vec![hide(node, true)]).unwrap();
        window.commit(vec![hide(node, false)]).unwrap();
        assert_told(&mut window, &[]);
        for width in [60.0, 50.0] {
            window
                .commit(vec![hide(node, true), resize(CHILD, width, 20.0)])
                .unwrap();
            assert_told(&mut window, &[]);
            window.commit(vec![hide(node, false)]).unwrap();
            assert_told(&mut window, &[(CHILD, [12.0, 12.0, width, 20.0])]);
        }
    }

    // Out of the tree it does not show either.
    window.commit(vec![remove(PARENT, CHILD)]).unwrap();
    window.commit(vec![resize(CHILD, 70.0, 20.0)]).unwrap();
    assert_told(&mut window, &[]);
    window.commit(vec![append(PARENT, CHILD)]).unwrap();
    assert_told(&mut window, &[(CHILD, [12.0, 12.0, 70.0, 20.0])]);
}

fn set_layer(layer: Layer) -> Op {
    patch(
        LAYER,
        PropsPatch {
            view: Patch::Set(layer).into(),
            ..PropsPatch::default()
        },
    )
}

#[gpui::test]
fn an_element_in_a_modal_or_sheet_is_told_when_that_opens(app: &mut TestAppContext) {
    let modal_layer = |open| {
        Layer::Modal(ModalLayer {
            open,
            ..ModalLayer::default()
        })
    };
    let sheet_layer = |open| Layer::Sheet(SheetLayer { open });
    for (closed, layer) in [
        (modal(false), &modal_layer as &dyn Fn(bool) -> Layer),
        (sheet(false), &sheet_layer),
    ] {
        let mut ops = vec![view(LAYER, closed), append(0, LAYER)];
        ops.extend(asking_box(LAYER, CHILD, 50.0, 20.0));
        let mut window = TestWindow::new(app, ops).unwrap();
        assert_told(&mut window, &[]);
        window.commit(vec![set_layer(layer(true))]).unwrap();
        // Told as soon as it is laid out, however the layer moves in.
        assert_eq!(
            layout_frames(&window.take_events()),
            [(CHILD, [0.0, 0.0, 50.0, 20.0])]
        );
        window.commit(vec![set_layer(layer(false))]).unwrap();
        window.step(1_000);
        window.commit(vec![set_layer(layer(true))]).unwrap();
        window.step(1_000);
        assert_eq!(layout_frames(&window.take_events()), []);
    }
}

#[gpui::test]
fn a_popover_is_told_its_size_and_no_place(app: &mut TestAppContext) {
    let popover = asking(Props {
        hidden: true,
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(ANCHOR)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Tab,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        ..styled(fixed(100.0, 60.0))
    });
    let mut ops = vec![
        view(ANCHOR, control()),
        append(0, ANCHOR),
        view(LAYER, popover),
        append(0, LAYER),
    ];
    ops.extend(asking_box(LAYER, CHILD, 50.0, 20.0));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_told(&mut window, &[]);
    window.commit(vec![hide(LAYER, false)]).unwrap();
    assert!(window.bounds(LAYER).unwrap().origin.y > gpui::px(0.0));
    assert_told(
        &mut window,
        &[
            (LAYER, [0.0, 0.0, 100.0, 60.0]),
            (CHILD, [0.0, 0.0, 50.0, 20.0]),
        ],
    );
}

fn with_second_window(mut ops: Vec<Op>) -> Vec<Op> {
    ops.push(Op::OpenWindow {
        root: id(SECOND),
        window: spec(),
    });
    ops
}

#[gpui::test]
fn what_js_was_told_goes_with_an_element_to_another_window(app: &mut TestAppContext) {
    let frame = [0.0, 0.0, 40.0, 40.0];
    let ops = asking_box(0, PARENT, 40.0, 40.0).to_vec();
    let mut main = TestWindow::new(app, with_second_window(ops)).unwrap();
    let mut beside = main.beside(SECOND);
    beside.draw();
    assert_told(&mut main, &[(PARENT, frame)]);
    main.commit(vec![remove(0, PARENT), append(SECOND, PARENT)])
        .unwrap();
    beside.draw();
    assert_told(&mut main, &[]);
    assert_eq!((kept(&mut main), kept(&mut beside)), ((0, 1), (1, 1)));
    // Below another element there it has another place.
    let mut ops = asking_box(SECOND, CHILD, 30.0, 10.0).to_vec();
    ops.extend([remove(SECOND, PARENT), append(SECOND, PARENT)]);
    main.commit(ops).unwrap();
    beside.draw();
    assert_told(
        &mut beside,
        &[
            (PARENT, [0.0, 10.0, 40.0, 40.0]),
            (CHILD, [0.0, 0.0, 30.0, 10.0]),
        ],
    );
}

#[gpui::test]
fn a_window_that_closes_takes_what_it_had_left_to_tell(app: &mut TestAppContext) {
    const COUNT: u64 = 20_000;
    let mut ops = with_second_window(Vec::new());
    ops.extend([view(PARENT, Props::default()), append(SECOND, PARENT)]);
    for node in MORE..MORE + COUNT {
        ops.extend(asking_box(PARENT, node, 10.0, 1.0));
    }
    let mut main = TestWindow::new(app, ops).unwrap();
    let mut beside = main.beside(SECOND);
    beside.draw();
    let posted = frames_of(&main).len() as u64;
    assert!(posted > 0 && posted < COUNT, "{posted}");
    drop(beside);
    let mut ops = Vec::new();
    for node in MORE..MORE + COUNT {
        ops.extend([remove(PARENT, node), Op::Destroy { id: id(node) }]);
    }
    ops.extend([
        remove(SECOND, PARENT),
        Op::Destroy { id: id(PARENT) },
        Op::CloseWindow { root: id(SECOND) },
    ]);
    main.commit(ops).unwrap();
    main.cx.run_until_parked();
    assert_told(&mut main, &[]);
    assert_eq!(kept(&mut main), (0, 0));
}

#[test]
fn a_replaced_session_tells_nothing_more() -> TestResult {
    const COUNT: u64 = 3_000;
    let mut stage = Stage::open()?;
    let first = stage.running();
    let mut ops = vec![view(PARENT, Props::default()), append(0, PARENT)];
    for node in MORE..MORE + COUNT {
        ops.extend(asking_box(PARENT, node, 10.0, 1.0));
    }
    stage.commit(ops);
    let told = |stage: &Stage, session| {
        let calls = stage.calls_of(session);
        calls
            .iter()
            .filter(|call| call.contains("LayoutChange"))
            .count() as u64
    };
    let posted = told(&stage, first);
    assert!(posted > 0 && posted < COUNT, "{posted}");
    let second = stage.replace_now()?;
    stage.commit(asking_box(0, PARENT, 10.0, 10.0).to_vec());
    stage.advance(700);
    for _ in 0..5 {
        stage.cx.update(gpui::Window::simulate_next_frame);
        stage.park();
        stage.redraw();
    }
    assert_eq!(told(&stage, first), posted);
    assert_eq!(
        told(&stage, second),
        1,
        "its own element, with the same identity"
    );
    Ok(())
}
