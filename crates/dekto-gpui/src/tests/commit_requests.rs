//! Scroll and focus requests a bundle may aim at any element core accepts (CTL-1): none
//! of them, in any window or state, may break the renderer or reach another element's
//! state.
use super::fixtures::*;
use super::support::TestWindow;
use super::*;
use crate::headless::ListScrollState;
use dekto_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata, ListScroll, Patch, PropsPatch,
    Scroll, ScrollOffset, ScrollTarget, TextInputProps, WindowExtent, WindowSpec,
};

const LIST: u64 = 65_536;
/// Three rows of 20 points in a 40-point list, so its end is at 20.
const ROWS: std::ops::Range<u64> = 65_537..65_540;
const VERTICAL: u64 = 65_540;
const HORIZONTAL: u64 = 65_541;
const HIDDEN: u64 = 65_542;
const DETACHED: u64 = 65_543;
const IN_ROW: u64 = 65_544;
const TALL: u64 = 65_545;
/// The second window's root, a scrolling View in it and that View's content.
const WINDOW: u64 = 1;
const BESIDE: u64 = 65_546;
const BESIDE_TALL: u64 = 65_547;

/// The Views of [`session`] that scroll one axis; none is a list.
const SCROLLING: [u64; 6] = [VERTICAL, HORIZONTAL, HIDDEN, DETACHED, IN_ROW, BESIDE];

const IDLE: ListScrollState = ListScrollState {
    waiting: false,
    holding: false,
};

fn scrolling(axis: Scroll) -> Props {
    Props {
        scroll: axis,
        ..styled(sized(50.0, 20.0))
    }
}

/// A mounted vertical list of 20-point rows.
pub(super) fn list() -> ListConfig {
    ListConfig {
        outline: false,
        reorder: false,
        selection: None,
        row_metadata: ListMetadata::default(),
        windowed: false,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(20.0).unwrap()),
        overscan: None,
        stick_to_end: false,
    }
}

pub(super) fn scroll(node: u64, target: ScrollTarget, animated: bool) -> Op {
    Op::ScrollList(ListScroll {
        id: id(node),
        target,
        animated,
    })
}

/// A list, a scrolling View in every state one can be in, and a second window.
fn session() -> Vec<Op> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(list())),
                ..styled(sized(100.0, 40.0))
            },
        ),
        append(0, LIST),
    ];
    for row in ROWS {
        ops.extend([view(row, styled(sized(100.0, 20.0))), append(LIST, row)]);
    }
    ops.extend([
        view(VERTICAL, scrolling(Scroll::Vertical)),
        append(0, VERTICAL),
        view(HORIZONTAL, scrolling(Scroll::Horizontal)),
        append(0, HORIZONTAL),
        view(
            HIDDEN,
            Props {
                hidden: true,
                ..scrolling(Scroll::Vertical)
            },
        ),
        append(0, HIDDEN),
        view(DETACHED, scrolling(Scroll::Vertical)),
        view(IN_ROW, scrolling(Scroll::Vertical)),
        append(ROWS.start, IN_ROW),
        view(TALL, styled(sized(50.0, 200.0))),
        append(VERTICAL, TALL),
        Op::OpenWindow {
            root: id(WINDOW),
            window: WindowSpec::new(
                WindowExtent::new(480.0).unwrap(),
                WindowExtent::new(360.0).unwrap(),
            ),
        },
        view(BESIDE, scrolling(Scroll::Vertical)),
        append(WINDOW, BESIDE),
        view(BESIDE_TALL, styled(sized(50.0, 200.0))),
        append(BESIDE, BESIDE_TALL),
    ]);
    ops
}

/// No list request waits or settles for any scrolling View, in either window.
fn assert_views_hold_no_list_state(main: &mut TestWindow, beside: &mut TestWindow) {
    for window in [main, beside] {
        for node in SCROLLING {
            assert_eq!(
                window.read(|surface| surface.renderer.list_scroll_state(id(node))),
                IDLE,
                "{node}"
            );
        }
    }
}

fn list_offset(window: &mut TestWindow) -> f32 {
    window
        .read(|surface| surface.renderer.scroll_offset(id(LIST)))
        .expect("the list scrolls")
        .y
        .into()
}

#[gpui::test]
fn a_scroll_request_for_a_view_never_reaches_the_list_state(app: &mut TestAppContext) {
    // The opening commit carries a request for a View in each window already.
    let mut ops = session();
    ops.extend(SCROLLING.map(|node| scroll(node, ScrollTarget::End, true)));
    let mut main = TestWindow::open(app);
    main.commit(ops).unwrap();
    let mut beside = main.beside(WINDOW);
    assert_views_hold_no_list_state(&mut main, &mut beside);

    let offset = ScrollTarget::Offset(ScrollOffset::new(30.0).unwrap());
    for target in [offset, ScrollTarget::End] {
        for animated in [false, true] {
            main.commit(
                SCROLLING
                    .map(|node| scroll(node, target, animated))
                    .to_vec(),
            )
            .unwrap();
            assert_views_hold_no_list_state(&mut main, &mut beside);
        }
    }

    // A list request between two of them is still served.
    assert!(list_offset(&mut main).abs() < f32::EPSILON);
    main.commit(vec![
        scroll(VERTICAL, ScrollTarget::End, false),
        scroll(LIST, ScrollTarget::End, false),
        scroll(BESIDE, ScrollTarget::End, false),
    ])
    .unwrap();
    assert!((list_offset(&mut main) - 20.0).abs() < f32::EPSILON);
    assert_views_hold_no_list_state(&mut main, &mut beside);
}

#[gpui::test]
fn a_scroll_request_survives_its_target_changing_between_list_and_view(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(session()).unwrap();
    let mut beside = main.beside(WINDOW);

    let turn = |node, list, axis| {
        patch(
            node,
            PropsPatch {
                list: Some(Box::new(list)),
                scroll: axis,
                ..PropsPatch::default()
            },
        )
    };
    // The list becomes a scrolling View and the View a list, under their requests.
    main.commit(vec![
        scroll(LIST, ScrollTarget::End, true),
        scroll(HORIZONTAL, ScrollTarget::End, false),
        turn(LIST, Patch::Reset, Patch::Set(Scroll::Vertical)),
        turn(HORIZONTAL, Patch::Set(list()), Patch::Reset),
    ])
    .unwrap();
    assert_eq!(
        main.read(|surface| surface.renderer.list_scroll_state(id(LIST))),
        IDLE
    );

    // A View moved to the other window in the commit that names it goes with its request.
    main.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(VERTICAL),
        },
        append(WINDOW, VERTICAL),
        scroll(VERTICAL, ScrollTarget::End, false),
    ])
    .unwrap();
    assert_views_hold_no_list_state(&mut main, &mut beside);
    assert!(beside.painted(VERTICAL).is_some());
    assert!(main.painted(VERTICAL).is_none());
}

#[gpui::test]
fn a_scroll_request_finds_its_list_wherever_the_commit_puts_it(app: &mut TestAppContext) {
    const DETACHED_LIST: u64 = 65_553;
    const HOLDER: u64 = 65_554;
    /// The root of a window opened by the commit that moves the list into it.
    const OPENED: u64 = 2;

    let remove = |parent, child| Op::Remove {
        parent: id(parent),
        child: id(child),
    };
    let end = || scroll(LIST, ScrollTarget::End, false);
    let start = || {
        let offset = ScrollOffset::new(0.0).unwrap();
        scroll(LIST, ScrollTarget::Offset(offset), false)
    };
    let at = |window: &mut TestWindow, offset: f32| {
        assert!((list_offset(window) - offset).abs() < f32::EPSILON);
    };
    let mut main = TestWindow::open(app);
    main.commit(session()).unwrap();
    let mut beside = main.beside(WINDOW);

    // Detached by the commit that names it, and created detached.
    main.commit(vec![
        remove(0, LIST),
        end(),
        view(
            DETACHED_LIST,
            Props {
                list: Some(Box::new(list())),
                ..styled(sized(100.0, 40.0))
            },
        ),
        scroll(DETACHED_LIST, ScrollTarget::End, false),
    ])
    .unwrap();

    // Into the second window, then detached there.
    main.commit(vec![append(WINDOW, LIST), end()]).unwrap();
    at(&mut beside, 20.0);
    main.commit(vec![remove(WINDOW, LIST), start()]).unwrap();

    // Back into the main window, then across again below an ancestor that moves.
    main.commit(vec![
        view(HOLDER, styled(sized(100.0, 40.0))),
        append(HOLDER, LIST),
        append(0, HOLDER),
        end(),
    ])
    .unwrap();
    at(&mut main, 20.0);
    main.commit(vec![remove(0, HOLDER), append(WINDOW, HOLDER), start()])
        .unwrap();
    at(&mut beside, 0.0);

    // Into a window the same commit opens.
    main.commit(vec![
        Op::OpenWindow {
            root: id(OPENED),
            window: WindowSpec::new(
                WindowExtent::new(480.0).unwrap(),
                WindowExtent::new(360.0).unwrap(),
            ),
        },
        remove(WINDOW, HOLDER),
        append(OPENED, HOLDER),
        end(),
    ])
    .unwrap();
    at(&mut main.beside(OPENED), 20.0);

    // Out of a window the same commit closes.
    main.commit(vec![
        remove(OPENED, HOLDER),
        append(0, HOLDER),
        Op::CloseWindow { root: id(OPENED) },
        start(),
    ])
    .unwrap();
    at(&mut main, 0.0);
}

#[gpui::test]
fn a_focus_request_for_any_element_leaves_both_windows_drawing(app: &mut TestAppContext) {
    const LABEL: u64 = 65_548;
    const SPAN: u64 = 65_549;
    const INPUT: u64 = 65_550;
    const BESIDE_INPUT: u64 = 65_551;
    const LAST: u64 = 65_552;

    let mut ops = session();
    ops.extend([
        text(LABEL, Props::default()),
        append(0, LABEL),
        text(SPAN, Props::default()),
        append(LABEL, SPAN),
    ]);
    let mut main = TestWindow::open(app);
    main.commit(ops).unwrap();
    let mut beside = main.beside(WINDOW);

    // No element here can take focus, so nothing may change, in this commit or later.
    let all = SCROLLING.into_iter().chain([LIST, ROWS.start, LABEL, SPAN]);
    let requests = all.flat_map(|node| [focus(node, false), focus(node, true)]);
    main.commit(requests.collect()).unwrap();
    assert_eq!(main.focus_target(), None);
    assert_eq!(beside.focus_target(), None);
    assert!(
        main.take_events()
            .iter()
            .all(|event| !matches!(event.kind, EventKind::Focus | EventKind::Blur))
    );

    // Elements that can, created, asked for and moved away from in one commit.
    let input = |node| Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            props: Props {
                style: sized(60.0, 20.0).into(),
                focusable: true.into(),
                ..Props::default()
            },
            ..TextInputProps::default()
        })),
    };
    main.commit(vec![
        input(INPUT),
        focus(INPUT, true),
        append(0, INPUT),
        input(BESIDE_INPUT),
        append(WINDOW, BESIDE_INPUT),
        focus(BESIDE_INPUT, true),
        focus(INPUT, false),
    ])
    .unwrap();
    assert_eq!(main.focus_target(), None);
    assert_eq!(beside.focus_target(), Some(id(BESIDE_INPUT)));
    main.commit(vec![
        view(LAST, styled(sized(10.0, 10.0))),
        append(0, LAST),
        focus(BESIDE_INPUT, false),
    ])
    .unwrap();
    assert_eq!(beside.focus_target(), None);
    assert!(main.painted(LAST).is_some());
    assert!(beside.painted(BESIDE_INPUT).is_some());
}
