//! Scroll requests for Views in layers, in other windows, in list rows and not laid out yet.
use super::super::windows::{SECOND, spec};
use super::*;
use dekto_core::{
    EstimatedItemExtent, IndexTarget, ItemExtent, Layer, ListConfig, ListExtent, ModalLayer,
    PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide,
    SheetLayer,
};

const LAYER: u64 = 65_590;
const ANCHOR: u64 = 65_589;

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
fn a_request_in_the_commit_that_opens_a_modal_or_sheet_lands_in_its_first_frame(
    app: &mut TestAppContext,
) {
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
        ops.extend(scrolled(LAYER, VIEW, CONTENT));
        let mut window = TestWindow::new(app, ops).unwrap();
        window
            .commit(vec![set_layer(layer(true)), to_end(VIEW, false)])
            .unwrap();
        assert_at(&mut window, VIEW, 900.0);

        window.commit(vec![to(VIEW, 0.0, true)]).unwrap();
        window.step(50);
        let at = 900.0 * (1.0 - travelled(50.0));
        assert_at(&mut window, VIEW, at);
        // Closing the layer hides the View, which ends the travel where it is.
        window.commit(vec![set_layer(layer(false))]).unwrap();
        window.step(1_000);
        window.commit(vec![set_layer(layer(true))]).unwrap();
        window.step(1_000);
        assert_at(&mut window, VIEW, at);
    }
}

#[gpui::test]
fn a_request_for_a_view_in_a_popover_waits_until_that_is_drawn(app: &mut TestAppContext) {
    let popover = Props {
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
        ..styled(fixed(100.0, 100.0))
    };
    let mut ops = vec![
        view(ANCHOR, control()),
        append(0, ANCHOR),
        view(LAYER, popover),
        append(0, LAYER),
    ];
    ops.extend(scrolled(LAYER, VIEW, CONTENT));
    let mut window = TestWindow::new(app, ops).unwrap();
    window.commit(vec![to_end(VIEW, false)]).unwrap();
    assert_at(&mut window, VIEW, 0.0);
    window.commit(vec![hide(LAYER, false)]).unwrap();
    assert_at(&mut window, VIEW, 900.0);
    window
        .commit(vec![hide(LAYER, true), to(VIEW, 0.0, false)])
        .unwrap();
    window
        .commit(vec![hide(LAYER, false), to(VIEW, 450.0, true)])
        .unwrap();
    window.step(250);
    assert_at(&mut window, VIEW, 450.0);

    // Without its anchor the popover is laid out but not drawn. A request then is carried
    // out at once, against the new content.
    window.commit(vec![hide(ANCHOR, true)]).unwrap();
    assert_eq!(window.painted(VIEW), None);
    window
        .commit(vec![resize(CONTENT, 100.0, 1_500.0), to_end(VIEW, false)])
        .unwrap();
    assert_at(&mut window, VIEW, 1_400.0);
    window.commit(vec![hide(ANCHOR, false)]).unwrap();
    assert_at(&mut window, VIEW, 1_400.0);
}

#[gpui::test]
fn a_hidden_view_keeps_its_latest_request_until_it_shows(app: &mut TestAppContext) {
    const HOLDER: u64 = LAYER;
    let mut ops = vec![view(HOLDER, Props::default()), append(0, HOLDER)];
    ops.extend(scrolled(HOLDER, VIEW, CONTENT));
    ops.push(hide(HOLDER, true));
    let mut window = TestWindow::new(app, ops).unwrap();
    window.commit(vec![to_end(VIEW, false)]).unwrap();
    window.commit(vec![to(VIEW, 300.0, true)]).unwrap();
    // It waits without asking for a frame.
    assert_eq!(window.step(1_000), 0);
    assert_at(&mut window, VIEW, 0.0);
    window.commit(vec![hide(HOLDER, false)]).unwrap();
    // Its time starts when it is drawn.
    assert_at(&mut window, VIEW, 0.0);
    window.step(50);
    assert_at(&mut window, VIEW, 300.0 * travelled(50.0));
    window.step(200);
    assert_at(&mut window, VIEW, 300.0);
    assert_at_rest(&mut window);

    // One that is made and then loses its axis is forgotten, whatever comes back.
    window
        .commit(vec![hide(HOLDER, true), to_end(VIEW, false)])
        .unwrap();
    window
        .commit(vec![scroll_along(VIEW, Scroll::Both)])
        .unwrap();
    window
        .commit(vec![
            scroll_along(VIEW, Scroll::Vertical),
            hide(HOLDER, false),
        ])
        .unwrap();
    assert_at(&mut window, VIEW, 300.0);
    assert_at_rest(&mut window);

    // One whose View is destroyed goes with it.
    window
        .commit(vec![hide(HOLDER, true), to_end(VIEW, false)])
        .unwrap();
    window
        .commit(vec![
            remove(HOLDER, VIEW),
            remove(VIEW, CONTENT),
            Op::Destroy { id: id(CONTENT) },
            Op::Destroy { id: id(VIEW) },
        ])
        .unwrap();
    assert_at_rest(&mut window);
}

#[gpui::test]
fn each_window_carries_out_the_requests_of_its_own_views(app: &mut TestAppContext) {
    const BESIDE: u64 = MORE;
    let mut ops = scrolled(0, VIEW, CONTENT);
    ops.push(Op::OpenWindow {
        root: id(SECOND),
        window: spec(),
    });
    ops.extend(scrolled(SECOND, BESIDE, BESIDE + 1));
    // The commit that opens the window already asks for the end.
    ops.push(to_end(BESIDE, false));
    let mut main = TestWindow::new(app, ops).unwrap();
    let mut beside = main.beside(SECOND);
    beside.draw();
    assert_at(&mut beside, BESIDE, 900.0);
    assert_at(&mut main, VIEW, 0.0);

    main.commit(vec![to(BESIDE, 100.0, true), to_end(VIEW, false)])
        .unwrap();
    assert_at(&mut main, VIEW, 900.0);
    assert_eq!(beside.step(50), 1);
    assert_at(&mut beside, BESIDE, 900.0 - 800.0 * travelled(50.0));
    assert_eq!(main.step(0), 0, "only the window that moves draws frames");

    // A View that changes windows mid-travel leaves the travel behind; a request in the
    // commit that moves it goes with it.
    main.commit(vec![remove(SECOND, BESIDE), append(0, BESIDE)])
        .unwrap();
    assert_ended(&mut beside);
    assert_at_rest(&mut main);
    main.commit(vec![
        remove(0, BESIDE),
        append(SECOND, BESIDE),
        to(BESIDE, 70.0, false),
    ])
    .unwrap();
    assert_at(&mut beside, BESIDE, 70.0);
}

/// A 200-point list at [`LAYER`] of `count` rows `height` points high, and a scroller of
/// 100 points in the last, at `MORE + count`.
fn in_last_row(count: u64, height: f64, extent: ListExtent) -> Vec<Op> {
    let config = ListConfig { extent, ..list() };
    let mut ops = vec![
        view(
            LAYER,
            Props {
                list: Some(Box::new(config)),
                ..styled(fixed(100.0, 200.0))
            },
        ),
        append(0, LAYER),
    ];
    for row in MORE..MORE + count {
        ops.extend([view(row, styled(fixed(100.0, height))), append(LAYER, row)]);
    }
    let last = MORE + count - 1;
    let inner = MORE + count;
    ops.extend(scrolled(last, inner, inner + 1));
    ops
}

#[gpui::test]
fn a_request_for_a_view_in_a_row_waits_for_the_row(app: &mut TestAppContext) {
    const ROWS: u64 = 60;
    const IN_ROW: u64 = MORE + ROWS;
    let fixed_rows = ListExtent::Fixed(ItemExtent::new(100.0).unwrap());
    let mut window = TestWindow::new(app, in_last_row(ROWS, 100.0, fixed_rows)).unwrap();
    window.commit(vec![to_end(IN_ROW, false)]).unwrap();
    assert_eq!(
        offsets(&mut window, IN_ROW),
        None,
        "no row, no scroll state"
    );
    assert_eq!(window.step(100), 0);
    let last = IndexTarget::new(59, 0.0, 0.0).unwrap();
    window
        .commit(vec![scroll(LAYER, ScrollTarget::Index(last), false)])
        .unwrap();
    assert_at(&mut window, IN_ROW, 900.0);

    // Out of the list's window its travel ends where it was.
    window.commit(vec![to(IN_ROW, 0.0, true)]).unwrap();
    window.step(50);
    let first = || {
        scroll(
            LAYER,
            ScrollTarget::Index(IndexTarget::new(0, 0.0, 0.0).unwrap()),
            false,
        )
    };
    window.commit(vec![first()]).unwrap();
    assert_ended(&mut window);
    window
        .commit(vec![scroll(LAYER, ScrollTarget::Index(last), false)])
        .unwrap();
    assert_at(&mut window, IN_ROW, 900.0 * (1.0 - travelled(50.0)));
}

#[gpui::test]
fn a_request_for_a_view_in_a_measured_row_lands_once_the_row_is_measured(app: &mut TestAppContext) {
    const ROWS: u64 = 300;
    const IN_ROW: u64 = MORE + ROWS;
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(1.0).unwrap());
    let mut ops = in_last_row(ROWS, 100.0, estimated);
    ops.extend([to_end(LAYER, false), to_end(IN_ROW, false)]);
    let mut window = TestWindow::new(app, ops).unwrap();
    settle(&mut window);
    assert_at(&mut window, IN_ROW, 900.0);
    assert_at_rest(&mut window);
}

#[gpui::test]
fn a_request_waits_while_the_row_of_its_view_is_owed_a_layout(app: &mut TestAppContext) {
    const ROWS: u64 = 150;
    const IN_ROW: u64 = MORE + ROWS;
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(1.0).unwrap());
    let mut window = TestWindow::new(app, in_last_row(ROWS, 1.0, estimated)).unwrap();
    settle(&mut window);
    assert_at(&mut window, IN_ROW, 0.0);
    // Every row changes, more than the list lays out in one frame, and the last comes last.
    let mut ops: Vec<Op> = (MORE..MORE + ROWS)
        .map(|row| resize(row, 100.0, 1.25))
        .collect();
    ops.extend([resize(IN_ROW + 1, 100.0, 2_000.0), to_end(IN_ROW, false)]);
    window.commit(ops).unwrap();
    assert_eq!(offsets(&mut window, IN_ROW), None);
    settle(&mut window);
    assert_at(&mut window, IN_ROW, 1_900.0);
}

/// Draws the frames a list asks for until its rows are measured.
fn settle(window: &mut TestWindow) {
    let mut frames = 0;
    while window.step(16) > 0 {
        frames += 1;
        assert!(frames < 100, "the list never settles");
    }
}
