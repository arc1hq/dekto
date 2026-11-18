//! A passive popover (the `ComboBox` popup) occludes what lies under it for every
//! pointer path, as an opaque surface does, without becoming blocking (CUA-5 C5-1).
//!
//! The window fixture puts a `ComboBox` at the top and a scrollable page right under it.
//! The page starts with a `TextInput` and a pressable, focusable View, so the popup's top
//! padding and first row lie over the `TextInput` and its second row over the View.
use super::{HitIndex, RegionKind};
use crate::headless::{Headless, PaintedBounds};
use gpui::{Bounds, point, px, size};
use tansy_core::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

// In creation order: core takes new IDs only in ascending order.
const INPUT: u64 = 65_536;
const CHEVRON: u64 = 65_537;
const PAGE: u64 = 65_538;
const BELOW_INPUT: u64 = 65_539;
const BELOW_BUTTON: u64 = 65_540;
const FILLER: u64 = 65_541;
const POPOVER: u64 = 65_542;
const LIST: u64 = 65_543;
const FIRST_ROW: u64 = 65_544;

/// The popover's padding: a band of the popup that holds no row.
const PADDING: f64 = 4.0;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("fixture ID: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(
        NonNegative::new(value).unwrap_or_else(|error| unreachable!("fixture size: {error}")),
    )
}

/// A fixed-size box that keeps its height inside the scrolling page.
fn sized(width: Option<f64>, height: f64) -> Style {
    Style {
        width: width.map(points),
        height: Some(points(height)),
        shrink: Some(NonNegative::ZERO),
        ..Style::default()
    }
}

fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

fn view(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(props),
    }
}

fn input(node: u64, width: f64, combobox: Option<Combobox>) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            combobox: combobox.map(Box::new),
            value: Some(String::new()),
            props: Props {
                focusable: true,
                style: sized(Some(width), 24.0).into(),
                ..Props::default()
            },
            ..TextInputProps::default()
        })),
    }
}

fn list_config() -> ListConfig {
    ListConfig {
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(
            ItemExtent::new(20.0).unwrap_or_else(|error| unreachable!("extent: {error}")),
        ),
        windowed: false,
        outline: false,
        reorder: false,
        overscan: None,
        row_metadata: ListMetadata::default(),
        selection: Some(SelectionConfig {
            mode: SelectionMode::Single,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        }),
    }
}

/// The scrolling page under the popup: a `TextInput`, then a pressable, focusable View
/// that declares `context_menu`, then filler that makes the page scroll.
fn page() -> Vec<Op> {
    vec![
        view(
            PAGE,
            Props {
                scroll: Scroll::Vertical,
                style: sized(Some(300.0), 200.0).into(),
                ..Props::default()
            },
        ),
        append(0, PAGE),
        input(BELOW_INPUT, 300.0, None),
        append(PAGE, BELOW_INPUT),
        view(
            BELOW_BUTTON,
            Props {
                focusable: true,
                press: true,
                context_menu: true,
                style: sized(Some(300.0), 24.0).into(),
                ..Props::default()
            },
        ),
        append(PAGE, BELOW_BUTTON),
        view(
            FILLER,
            Props {
                style: sized(Some(300.0), 1000.0).into(),
                ..Props::default()
            },
        ),
        append(PAGE, FILLER),
    ]
}

fn fixture() -> Result<Vec<Op>, Box<dyn std::error::Error>> {
    let pad = NonNegative::new(PADDING)?;
    let mut ops = vec![
        input(
            INPUT,
            200.0,
            Some(Combobox {
                list: Some(id(LIST)),
                button: Some(id(CHEVRON)),
            }),
        ),
        append(0, INPUT),
        view(
            CHEVRON,
            Props {
                focusable: true,
                press: true,
                style: Style {
                    position: Some(Position::Absolute),
                    inset: Some(Edges {
                        top: SignedLength::Points(Finite::new(0.0)?),
                        left: SignedLength::Points(Finite::new(220.0)?),
                        right: SignedLength::Auto,
                        bottom: SignedLength::Auto,
                    }),
                    ..sized(Some(24.0), 24.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, CHEVRON),
        view(
            POPOVER,
            Props {
                view: Layer::Popover(PopoverLayer {
                    anchor: PopoverAnchor::Node(id(INPUT)),
                    navigation: PopoverNavigation::None,
                    side: PopoverSide::Bottom,
                    align: PopoverAlign::Start,
                    offset: NonNegative::ZERO,
                    match_width: false,
                    initial_focus: PopoverInitialFocus::First,
                })
                .into(),
                style: Style {
                    width: Some(points(200.0)),
                    padding: Some(Edges {
                        top: pad,
                        right: pad,
                        bottom: pad,
                        left: pad,
                    }),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, POPOVER),
        view(
            LIST,
            Props {
                list: Some(Box::new(list_config())),
                style: sized(None, 40.0).into(),
                ..Props::default()
            },
        ),
        append(POPOVER, LIST),
    ];
    ops.splice(4..4, page());
    for row in FIRST_ROW..FIRST_ROW + 3 {
        ops.extend([view(row, Props::default()), append(LIST, row)]);
    }
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        3,
        vec![ListRun { start: 0, count: 3 }].into(),
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 3,
        }]
        .into(),
    )?)));
    Ok(ops)
}

/// The open popup with the `ComboBox` input focused by a click, its events taken.
fn open() -> Result<Headless, Box<dyn std::error::Error>> {
    let mut native = Headless::new()?;
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops: fixture()?,
    })?;
    native.apply_next()?;
    let field = painted(&mut native, INPUT)?;
    let at = (field.x + 10.0, field.y + 10.0);
    native.press_down(at);
    native.release(at);
    native.take_events();
    assert_eq!(native.blocking_test_focus(), Some(id(INPUT)));
    Ok(native)
}

fn painted(native: &mut Headless, node: u64) -> Result<PaintedBounds, String> {
    native
        .painted_bounds(id(node))
        .ok_or_else(|| format!("{node} was not painted"))
}

fn contains(bounds: PaintedBounds, (x, y): (f32, f32)) -> bool {
    x >= bounds.x && x < bounds.x + bounds.width && y >= bounds.y && y < bounds.y + bounds.height
}

/// The centre-left point of popup row `index`, checked to lie over `beneath`.
fn row_over(
    native: &mut Headless,
    index: u16,
    beneath: u64,
) -> Result<(f32, f32), Box<dyn std::error::Error>> {
    let list = painted(native, LIST)?;
    let at = (list.x + 10.0, list.y + f32::from(index) * 20.0 + 10.0);
    assert!(
        contains(painted(native, beneath)?, at),
        "row {index} at {at:?}"
    );
    Ok(at)
}

/// A point in the popup's top padding, checked to lie over the `TextInput` below.
fn padding_point(native: &mut Headless) -> Result<(f32, f32), Box<dyn std::error::Error>> {
    let popover = painted(native, POPOVER)?;
    let list = painted(native, LIST)?;
    let at = (popover.x + 10.0, popover.y + 1.0);
    assert!(at.1 < list.y, "the point lies above the first row");
    assert!(contains(painted(native, BELOW_INPUT)?, at));
    Ok(at)
}

fn row_action(row: u64, index: u32) -> Event {
    Event {
        node: id(LIST),
        kind: EventKind::RowAction(RowAction {
            row: id(row),
            index,
        }),
    }
}

fn close() -> Event {
    Event {
        node: id(POPOVER),
        kind: EventKind::RequestClose,
    }
}

fn press_event(node: u64) -> Event {
    Event {
        node: id(node),
        kind: EventKind::Press,
    }
}

#[test]
fn a_row_over_a_text_input_highlights_and_commits_and_the_input_gets_nothing() -> TestResult {
    let mut native = open()?;
    let at = row_over(&mut native, 0, BELOW_INPUT)?;
    native.move_pointer(at);
    let events = native.take_events();
    assert!(
        matches!(
            events.as_slice(),
            [Event { node, kind: EventKind::SelectionChange(selection) }]
                if *node == id(LIST) && selection.cursor == Some(0)
        ),
        "{events:?}"
    );
    assert!(!native.hovered().contains(&id(BELOW_INPUT)));
    assert_eq!(native.cursor(), Cursor::Default);
    native.press_down(at);
    assert!(native.pressed().is_empty());
    assert_eq!(native.blocking_test_focus(), Some(id(INPUT)));
    native.release(at);
    assert_eq!(
        native.take_events(),
        vec![row_action(FIRST_ROW, 0), close()]
    );
    assert_eq!(native.blocking_test_focus(), Some(id(INPUT)));
    Ok(())
}

#[test]
fn a_row_over_a_button_never_presses_the_button() -> TestResult {
    let mut native = open()?;
    let at = row_over(&mut native, 1, BELOW_BUTTON)?;
    native.move_pointer(at);
    native.take_events();
    native.press_down(at);
    assert!(
        !native.pressed().contains(&id(BELOW_BUTTON)),
        "{:?}",
        native.pressed()
    );
    assert!(!native.hovered().contains(&id(BELOW_BUTTON)));
    native.release(at);
    assert_eq!(
        native.take_events(),
        vec![row_action(FIRST_ROW + 1, 1), close()]
    );
    assert_eq!(native.blocking_test_focus(), Some(id(INPUT)));
    Ok(())
}

#[test]
fn the_popup_padding_presses_hovers_and_focuses_nothing_and_keeps_the_popup() -> TestResult {
    let mut native = open()?;
    let at = padding_point(&mut native)?;
    native.move_pointer(at);
    native.take_events();
    assert!(!native.hovered().contains(&id(BELOW_INPUT)));
    assert_eq!(native.cursor(), Cursor::Default);
    native.press_down(at);
    assert!(native.pressed().is_empty());
    native.release(at);
    assert_eq!(native.take_events(), Vec::new());
    assert_eq!(native.blocking_test_focus(), Some(id(INPUT)));
    // Still open: a row press commits.
    let row = row_over(&mut native, 0, BELOW_INPUT)?;
    native.press_down(row);
    native.release(row);
    assert_eq!(
        native.take_events().last(),
        Some(&close()),
        "the popup was still open"
    );
    Ok(())
}

#[test]
fn wheel_over_the_popup_never_scrolls_the_page_below() -> TestResult {
    let mut native = open()?;
    let padding = padding_point(&mut native)?;
    native.scroll_at(padding, 0.0, -30.0);
    assert_eq!(
        native.scroll_offset(id(PAGE)).map(|offset| offset.y),
        Some(0.0)
    );
    // Over a row the popup's own list scrolls to its end, and the rest goes nowhere.
    let row = row_over(&mut native, 0, BELOW_INPUT)?;
    native.scroll_at(row, 0.0, -100.0);
    assert_eq!(
        native.scroll_offset(id(LIST)).map(|offset| offset.y),
        Some(20.0)
    );
    assert_eq!(
        native.scroll_offset(id(PAGE)).map(|offset| offset.y),
        Some(0.0)
    );
    // Control: the page beside the popup does scroll.
    let beside = (250.0, padding.1);
    assert!(contains(painted(&mut native, PAGE)?, beside));
    native.scroll_at(beside, 0.0, -30.0);
    assert_eq!(
        native.scroll_offset(id(PAGE)).map(|offset| offset.y),
        Some(30.0)
    );
    // Once the popup is gone the page under its former box scrolls again.
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Remove {
                parent: id(0),
                child: id(POPOVER),
            },
            Op::Destroy { id: id(POPOVER) },
        ],
    })?;
    native.apply_next()?;
    native.scroll_at(padding, 0.0, -30.0);
    assert_eq!(
        native.scroll_offset(id(PAGE)).map(|offset| offset.y),
        Some(60.0)
    );
    Ok(())
}

#[test]
fn a_press_outside_the_popup_closes_it_and_reaches_what_it_hits() -> TestResult {
    let mut native = open()?;
    let button = painted(&mut native, BELOW_BUTTON)?;
    let popover = painted(&mut native, POPOVER)?;
    let at = (250.0, button.y + 10.0);
    assert!(!contains(popover, at));
    native.press_down(at);
    assert!(native.pressed().contains(&id(BELOW_BUTTON)));
    native.release(at);
    assert_eq!(
        native.take_events(),
        vec![
            close(),
            Event {
                node: id(INPUT),
                kind: EventKind::Blur,
            },
            Event {
                node: id(BELOW_BUTTON),
                kind: EventKind::Focus,
            },
            press_event(BELOW_BUTTON),
        ]
    );
    assert_eq!(native.blocking_test_focus(), Some(id(BELOW_BUTTON)));
    Ok(())
}

#[test]
fn a_press_outside_the_popup_on_another_input_focuses_it() -> TestResult {
    let mut native = open()?;
    let below = painted(&mut native, BELOW_INPUT)?;
    let at = (250.0, below.y + 10.0);
    assert!(!contains(painted(&mut native, POPOVER)?, at));
    native.press_down(at);
    native.release(at);
    assert_eq!(native.take_events().first(), Some(&close()));
    assert_eq!(native.blocking_test_focus(), Some(id(BELOW_INPUT)));
    Ok(())
}

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<gpui::Pixels> {
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

/// A frame with a pressable, context-menu node `below` painted under passive popover
/// `popover`, whose box covers `(20, 20)..(60, 60)` and holds no region of its own.
fn index_with_passive_box(below: NodeId, popover: NodeId) -> HitIndex {
    let viewport = bounds(0.0, 0.0, 200.0, 200.0);
    let mut index = HitIndex::default();
    index.begin(viewport);
    index.push(
        below,
        bounds(0.0, 0.0, 100.0, 100.0),
        viewport,
        RegionKind::View,
        true,
    );
    index.passive_popover_box(popover, bounds(20.0, 20.0, 40.0, 40.0));
    index
}

#[test]
fn the_passive_box_stops_context_menu_presses_and_hover_inside_it_only() {
    let (below, popover) = (id(BELOW_BUTTON), id(POPOVER));
    let mut index = index_with_passive_box(below, popover);
    let inside = point(px(30.0), px(30.0));
    let outside = point(px(10.0), px(10.0));
    assert_eq!(index.context_target(inside, |node| node == below), None);
    assert_eq!(
        index.context_target(outside, |node| node == below),
        Some(below)
    );
    assert_eq!(index.hover_target(inside), Some(popover));
    assert_eq!(index.hover_target_scan(inside), Some(popover));
    assert_eq!(index.press(inside), None);
    index.cancel_presses();
    assert_eq!(index.press(outside), Some(below));
    // Not a blocking popover's box: nothing consumes the press before normal handling.
    assert!(index.popover_press(inside).is_none());
}

#[test]
fn a_passive_box_above_a_blocking_popover_is_not_its_outside() {
    let viewport = bounds(0.0, 0.0, 200.0, 200.0);
    let (blocking, passive) = (id(LIST), id(POPOVER));
    let mut index = HitIndex::default();
    index.begin(viewport);
    index.dismiss_popover(blocking);
    index.popover_box(blocking, bounds(100.0, 100.0, 50.0, 50.0));
    index.passive_popover_box(passive, bounds(20.0, 20.0, 40.0, 40.0));
    assert!(index.popover_press(point(px(30.0), px(30.0))).is_none());
    assert!(matches!(
        index.popover_press(point(px(10.0), px(10.0))),
        Some(super::PopoverPress::Dismiss(node)) if node == blocking
    ));
}
