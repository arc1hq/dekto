//! `layout_change` (CTL-1): the frame each element that asks is told, when it is told it
//! again, and what a frame in which nothing changed costs. `shown` covers elements that do
//! not show, layers and windows, `lists` the rows of lists, `motion` what moves a layout
//! without a commit, `cap` large numbers of them and `hostile` random commits.
use super::scroll_requests::{fixed, resize, scrolled};
use super::split_drag::{mount, plain, split};
use super::support::TestWindow;
use super::{fixtures::*, *};
use dekto_core::{
    Edges, Event, EventKind, Finite, LayoutChange, Length, MAX_MAGNITUDE, NonNegative, Patch,
    Position, PropsPatch, SignedLength, TextInputProps, ViewPatch,
};

mod cap;
mod hostile;
mod lists;
mod motion;
mod shown;

/// The parent of most elements under test, under the root.
const PARENT: u64 = 65_600;
const CHILD: u64 = 65_601;
/// Free for a test's own elements.
const MORE: u64 = 65_700;
/// The View that `split_drag::mount` makes a split of; its panes follow.
const SPLIT: u64 = 65_536;

/// A patch that makes `node` ask for its frames, or stop.
fn observe(node: u64, asks: bool) -> Op {
    patch(
        node,
        PropsPatch {
            view: ViewPatch {
                layout_change: Patch::Set(asks),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// `props` of an element that asks for its frames.
fn asking(mut props: Props) -> Props {
    props.layout_change = true;
    props
}

/// A View of `width` x `height` points that asks, in `parent`.
fn asking_box(parent: u64, node: u64, width: f64, height: f64) -> [Op; 2] {
    [
        view(node, asking(styled(fixed(width, height)))),
        append(parent, node),
    ]
}

/// `x`, `y`, `width` and `height`.
fn numbers(frame: LayoutChange) -> [f64; 4] {
    [
        frame.x.get(),
        frame.y.get(),
        frame.width.get(),
        frame.height.get(),
    ]
}

/// The frame `event` reports. Panics on any other event.
fn reported(event: &Event) -> (u64, [f64; 4]) {
    match event.kind {
        EventKind::LayoutChange(frame) => (event.node.get(), numbers(frame)),
        ref other => panic!("{other:?}"),
    }
}

/// The frames `events` report, without the other events.
fn layout_frames(events: &[Event]) -> Vec<(u64, [f64; 4])> {
    events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::LayoutChange(_)))
        .map(reported)
        .collect()
}

/// The frames posted since the last call. Panics on any other event.
fn frames_of(window: &TestWindow) -> Vec<(u64, [f64; 4])> {
    window.take_events().iter().map(reported).collect()
}

/// Asserts that exactly `expected` was posted since the last look, in that order, that
/// nothing asks for another frame, and that the next frames post nothing and compare
/// nothing.
#[track_caller]
fn assert_told(window: &mut TestWindow, expected: &[(u64, [f64; 4])]) {
    assert_eq!(frames_of(window), expected);
    assert_eq!(window.step(16), 0, "a frame was asked for");
    let before = window.counters();
    window.draw();
    window.draw();
    assert_eq!((window.counters() - before).layout_events, 0);
    assert_eq!(frames_of(window), []);
}

/// A padded, bordered parent of 300 points in which the first child starts at (12, 12).
fn bordered() -> Vec<Op> {
    vec![
        view(
            PARENT,
            styled(Style {
                padding: Some([number(10.0); 4].into()),
                border_width: Some([number(2.0); 4].into()),
                ..fixed(300.0, 300.0)
            }),
        ),
        append(0, PARENT),
    ]
}

#[gpui::test]
fn every_kind_that_can_ask_is_told_its_border_box_in_its_parents(app: &mut TestAppContext) {
    const INPUT: u64 = MORE;
    const IMAGE: u64 = MORE + 1;
    const TEXT: u64 = MORE + 2;
    let style = |height| Style {
        padding: Some([number(3.0); 4].into()),
        ..fixed(50.0, height)
    };
    let mut ops = bordered();
    ops.extend([
        view(CHILD, asking(styled(style(20.0)))),
        append(PARENT, CHILD),
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(TextInputProps {
                props: asking(styled(style(30.0))),
                ..TextInputProps::default()
            })),
        },
        append(PARENT, INPUT),
        super::image_layout::image(IMAGE, fixed(50.0, 40.0)),
        observe(IMAGE, true),
        append(PARENT, IMAGE),
        text(TEXT, asking(styled(style(25.0)))),
        raw(TEXT + 1, "Paragraph"),
        append(TEXT, TEXT + 1),
        append(PARENT, TEXT),
        // One that does not ask moves nobody and is told nothing.
        view(MORE + 10, styled(fixed(5.0, 5.0))),
        append(PARENT, MORE + 10),
    ]);
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_told(
        &mut window,
        &[
            (CHILD, [12.0, 12.0, 50.0, 20.0]),
            (INPUT, [12.0, 32.0, 50.0, 30.0]),
            (IMAGE, [12.0, 62.0, 50.0, 40.0]),
            (TEXT, [12.0, 102.0, 50.0, 25.0]),
        ],
    );

    // The ones below a child that grows move. The child itself only changes its height.
    window.commit(vec![resize(IMAGE, 50.0, 45.0)]).unwrap();
    assert_told(
        &mut window,
        &[
            (IMAGE, [12.0, 62.0, 50.0, 45.0]),
            (TEXT, [12.0, 107.0, 50.0, 25.0]),
        ],
    );
}

#[gpui::test]
fn a_frame_without_a_new_layout_costs_one_comparison(app: &mut TestAppContext) {
    let mut ops = scrolled(0, PARENT, CHILD);
    ops.extend([observe(CHILD, true), observe(PARENT, true)]);
    ops.extend(asking_box(CHILD, MORE, 40.0, 40.0));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_told(
        &mut window,
        &[
            (PARENT, [0.0, 0.0, 100.0, 100.0]),
            (CHILD, [0.0, 0.0, 100.0, 1_000.0]),
            (MORE, [0.0, 0.0, 40.0, 40.0]),
        ],
    );
    // Scrolling moves the content on screen, not in its parent's border box.
    let before = window.counters();
    for _ in 0..5 {
        window.wheel((50.0, 50.0), -30.0);
    }
    assert_eq!(window.bounds(CHILD).unwrap().origin.y, gpui::px(-150.0));
    // Nor does a colour.
    window
        .commit(one_patch(
            PARENT,
            PropsPatch {
                style: Patch::Set(
                    Style {
                        background: Some([1, 2, 3, 255].into()),
                        ..fixed(100.0, 100.0)
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        ))
        .unwrap();
    assert_eq!((window.counters() - before).layout_events, 0);
    // A layout that changes no frame compares all and posts none.
    let before = window.counters();
    window
        .commit(vec![
            view(MORE + 1, styled(fixed(10.0, 10.0))),
            append(CHILD, MORE + 1),
        ])
        .unwrap();
    assert_eq!((window.counters() - before).layout_events, 3);
    assert_told(&mut window, &[]);

    // Nothing is compared once nobody asks.
    window
        .commit(
            [PARENT, CHILD, MORE]
                .map(|node| observe(node, false))
                .into(),
        )
        .unwrap();
    let before = window.counters();
    window.commit(vec![resize(MORE, 60.0, 60.0)]).unwrap();
    assert_eq!((window.counters() - before).layout_events, 0);
    assert_told(&mut window, &[]);
    assert_eq!(kept(&mut window), (0, 0));
}

/// How many elements of the window ask, and how many frames the session has told.
fn kept(window: &mut TestWindow) -> (usize, usize) {
    window.read_with(|surface, cx| {
        (
            surface.renderer.layout_observers(),
            surface.core.read(cx).told_frames.frames.len(),
        )
    })
}

#[gpui::test]
fn frames_are_whole_device_pixels_in_points(app: &mut TestAppContext) {
    let mut window = TestWindow::open_scaled(app, 1.0);
    let mut ops = asking_box(0, PARENT, 20.0, 10.3).to_vec();
    ops.extend(asking_box(0, CHILD, 20.0, 10.0));
    window.commit(ops).unwrap();
    assert_told(
        &mut window,
        &[
            (PARENT, [0.0, 0.0, 20.0, 10.0]),
            (CHILD, [0.0, 10.0, 20.0, 10.0]),
        ],
    );
    let rescale = |window: &mut TestWindow, scale| {
        window.cx.update(|window, _| {
            window.set_scale_factor(scale);
            window.refresh();
        });
    };
    // 10.3 points are 21 of the smaller pixels. What stays a whole point is not told again.
    rescale(&mut window, 2.0);
    assert_told(
        &mut window,
        &[
            (PARENT, [0.0, 0.0, 20.0, 10.5]),
            (CHILD, [0.0, 10.5, 20.0, 10.0]),
        ],
    );
    rescale(&mut window, 4.0);
    assert_told(
        &mut window,
        &[
            (PARENT, [0.0, 0.0, 20.0, 10.25]),
            (CHILD, [0.0, 10.25, 20.0, 10.0]),
        ],
    );
    window.commit(vec![resize(PARENT, 20.0, 10.0)]).unwrap();
    assert_told(
        &mut window,
        &[
            (PARENT, [0.0, 0.0, 20.0, 10.0]),
            (CHILD, [0.0, 10.0, 20.0, 10.0]),
        ],
    );
    rescale(&mut window, 2.0);
    assert_told(&mut window, &[]);
}

#[gpui::test]
fn a_box_that_ends_inside_a_pixel_is_told_in_whole_ones(app: &mut TestAppContext) {
    let third = Style {
        width: Some(Length::Percent(NonNegative::new(33.3).unwrap())),
        height: Some(points(10.0)),
        ..Style::default()
    };
    // 33.3 pixels, then 66.6 of half a point.
    for (scale, width) in [(1.0, 33.0), (2.0, 33.5)] {
        let mut window = TestWindow::open_scaled(app, scale);
        let row = Style {
            direction: Some(dekto_core::Direction::Row),
            ..fixed(100.0, 10.0)
        };
        let mut ops = vec![
            view(PARENT, styled(row)),
            append(0, PARENT),
            view(CHILD, asking(styled(third.clone()))),
            append(PARENT, CHILD),
        ];
        ops.extend(asking_box(PARENT, MORE, 20.0, 10.0));
        window.commit(ops).unwrap();
        assert_told(
            &mut window,
            &[
                (CHILD, [0.0, 0.0, width, 10.0]),
                (MORE, [width, 0.0, 20.0, 10.0]),
            ],
        );
    }
}

#[gpui::test]
fn a_length_no_event_can_carry_is_told_as_the_largest_one(app: &mut TestAppContext) {
    let far = |by: f64| {
        let inset = Finite::new(by).unwrap();
        asking(styled(Style {
            position: Some(Position::Absolute),
            inset: Some(Edges::from([
                SignedLength::Points(inset),
                SignedLength::Auto,
                SignedLength::Auto,
                SignedLength::Points(inset),
            ])),
            margin: Some(super::support::margins([inset; 4])),
            ..fixed(10.0, 10.0)
        }))
    };
    let mut window = TestWindow::new(
        app,
        vec![
            view(PARENT, far(MAX_MAGNITUDE)),
            append(0, PARENT),
            view(CHILD, far(-MAX_MAGNITUDE)),
            append(0, CHILD),
        ],
    )
    .unwrap();
    let (high, low) = (MAX_MAGNITUDE, -MAX_MAGNITUDE);
    assert_told(
        &mut window,
        &[
            (PARENT, [high, high, 10.0, 10.0]),
            (CHILD, [low, low, 10.0, 10.0]),
        ],
    );
}

#[gpui::test]
fn each_time_an_element_starts_to_ask_it_is_told_once(app: &mut TestAppContext) {
    let frame = [0.0, 0.0, 40.0, 40.0];
    let mut window = TestWindow::new(app, asking_box(0, PARENT, 40.0, 40.0).to_vec()).unwrap();
    assert_told(&mut window, &[(PARENT, frame)]);
    for _ in 0..3 {
        window.commit(vec![observe(PARENT, false)]).unwrap();
        assert_told(&mut window, &[]);
        assert_eq!(kept(&mut window), (0, 0));
        window.commit(vec![observe(PARENT, true)]).unwrap();
        assert_told(&mut window, &[(PARENT, frame)]);
    }
    // Two commits and one frame after them.
    window.commit(vec![observe(PARENT, false)]).unwrap();
    window.commit(vec![observe(PARENT, true)]).unwrap();
    assert_told(&mut window, &[(PARENT, frame)]);
    // A commit that takes the interest away and gives it back has changed nothing.
    window
        .commit(vec![observe(PARENT, false), observe(PARENT, true)])
        .unwrap();
    assert_told(&mut window, &[]);
    // One that starts and stops in a commit never asked.
    window.commit(vec![observe(PARENT, false)]).unwrap();
    window
        .commit(vec![observe(PARENT, true), observe(PARENT, false)])
        .unwrap();
    assert_told(&mut window, &[]);

    // An element that is destroyed is forgotten, with what was told of it.
    window.commit(vec![observe(PARENT, true)]).unwrap();
    assert_eq!(kept(&mut window), (1, 1));
    window
        .commit(vec![remove(0, PARENT), Op::Destroy { id: id(PARENT) }])
        .unwrap();
    assert_eq!(kept(&mut window), (0, 0));
}

/// Takes the split declaration from [`SPLIT`], which retires its event channels.
fn end_split() -> Vec<Op> {
    one_patch(
        SPLIT,
        PropsPatch {
            view: ViewPatch {
                split: Patch::Reset,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

#[gpui::test]
fn a_frame_that_a_retirement_may_have_dropped_is_told_again(app: &mut TestAppContext) {
    let mut ops = mount(
        split(dekto_core::Direction::Row, 201.0, 100.0),
        vec![plain(100.0), plain(100.0)],
    );
    ops.extend([observe(SPLIT, true)]);
    ops.extend(asking_box(0, CHILD, 40.0, 40.0));
    let mut window = TestWindow::new(app, ops).unwrap();
    let split_frame = (SPLIT, [0.0, 0.0, 201.0, 100.0]);
    assert_eq!(
        layout_frames(&window.take_events()),
        [split_frame, (CHILD, [0.0, 100.0, 40.0, 40.0])]
    );
    // Ending the split gives up its channel, and every pending value of the View with it.
    window.commit(end_split()).unwrap();
    assert_told(&mut window, &[split_frame]);
}

#[gpui::test]
fn a_retirement_in_a_window_whose_layout_stands_is_told_too(app: &mut TestAppContext) {
    // The View's own style lays it out as the split does.
    let direction = dekto_core::Direction::Row;
    let props = Props {
        style: Style {
            direction: Some(direction),
            column_gap: Some(number(1.0)),
            ..fixed(201.0, 100.0)
        }
        .into(),
        ..split(direction, 201.0, 100.0)
    };
    let ops = mount(asking(props), Vec::new());
    let mut window = TestWindow::new(app, ops).unwrap();
    let frame = (SPLIT, [0.0, 0.0, 201.0, 100.0]);
    assert_told(&mut window, &[frame]);
    let layouts = window.read(|surface| surface.renderer.layout_generation());
    window.commit(end_split()).unwrap();
    assert_told(&mut window, &[frame]);
    let after = window.read(|surface| surface.renderer.layout_generation());
    assert_eq!(after, layouts);
}

#[gpui::test]
fn an_element_that_starts_to_ask_is_told_though_no_layout_runs(app: &mut TestAppContext) {
    let mut ops = mount(
        split(dekto_core::Direction::Row, 201.0, 100.0),
        vec![plain(100.0), plain(100.0)],
    );
    ops.extend(asking_box(0, CHILD, 40.0, 40.0));
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_eq!(layout_frames(&window.take_events()).len(), 1);
    // The split keeps a channel of its own, so core retires nothing when the interest goes.
    for _ in 0..2 {
        window.commit(vec![observe(SPLIT, true)]).unwrap();
        assert_told(&mut window, &[(SPLIT, [0.0, 0.0, 201.0, 100.0])]);
        assert_eq!(kept(&mut window), (2, 2));
        window.commit(vec![observe(SPLIT, false)]).unwrap();
        assert_told(&mut window, &[]);
        assert_eq!(kept(&mut window), (1, 1));
    }
}

#[gpui::test]
fn a_text_inside_a_text_has_no_frame_until_it_is_a_paragraph(app: &mut TestAppContext) {
    const SPAN: u64 = MORE;
    let mut ops = bordered();
    ops.extend([
        text(CHILD, styled(fixed(80.0, 10.0))),
        text(SPAN, asking(styled(fixed(80.0, 20.0)))),
        raw(SPAN + 1, "word"),
        append(SPAN, SPAN + 1),
        append(CHILD, SPAN),
        append(PARENT, CHILD),
    ]);
    let mut window = TestWindow::new(app, ops).unwrap();
    assert_told(&mut window, &[]);
    assert_eq!(kept(&mut window), (0, 0));
    window
        .commit(vec![remove(CHILD, SPAN), append(PARENT, SPAN)])
        .unwrap();
    let frame = (SPAN, [12.0, 22.0, 80.0, 20.0]);
    assert_told(&mut window, &[frame]);
    // Back in the other Text it keeps quiet, and is not told again what it knows.
    window
        .commit(vec![remove(PARENT, SPAN), append(CHILD, SPAN)])
        .unwrap();
    assert_told(&mut window, &[]);
    window
        .commit(vec![remove(CHILD, SPAN), append(PARENT, SPAN)])
        .unwrap();
    assert_told(&mut window, &[]);
}
