//! The first click on a control in a window behind (hue-13). `AppKit` asks the control
//! whether it wants the click that brings its window forward; the surface answers for its
//! own, and hears the click before it hears that the window is key. A click with Command alone
//! held leaves the window behind, and `AppKit` gives it to every control unasked; what those
//! do with it is here too. Rows have their tests in `reorder/pointer_selection/first_click`.
use super::support::{TestWindow, comes_forward};
use super::{fixtures::*, *};
use dekto_core::{
    Accessibility, AccessibilityRole, DateMode, Direction, FocusGroup, ItemExtent, ListAxis,
    ListConfig, ListExtent, ListMetadata, Multiline, SliderProps, Split, SplitPane, SplitThickness,
    StepperProps, Table, TextInputProps, ViewDeclarations, editing,
};
use gpui::{EntityInputHandler, Modifiers, Pixels, Point};
use std::ops::Range;

/// A plain View at the window's top-left corner, 400 x 300, that takes no press.
const PAGE: u64 = 65_536;
/// What the test clicks, in [`PAGE`].
const ITEM: u64 = 65_537;
const CHILD: u64 = 65_538;
const INNER: u64 = 65_539;
const RAW: u64 = 65_540;
const NEXT: u64 = 65_541;
const NEXT_RAW: u64 = 65_542;
const FRAME: u64 = 65_543;
const GRID: u64 = 65_544;
const DAY: u64 = 65_545;
const BOX: u64 = 65_546;
const SHEET: u64 = 65_547;
const SECOND: u64 = 65_548;
const FIELD: u64 = 65_549;

const PLAIN: Modifiers = Modifiers {
    platform: false,
    shift: false,
    control: false,
    alt: false,
    function: false,
};

/// The window stays behind after a click with Command alone held.
const COMMAND: Modifiers = Modifiers {
    platform: true,
    ..PLAIN
};

/// With Shift beside it, it does not.
const COMMAND_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..COMMAND
};

/// `items` after a [`PAGE`] they append themselves to. The nodes are created in the order of
/// their ids, as a batch must.
fn page(items: Vec<Op>) -> Vec<Op> {
    let mut ops = vec![view(PAGE, styled(sized(400.0, 300.0))), append(0, PAGE)];
    ops.extend(items);
    ops.sort_by_key(|op| match op {
        Op::Create { id, .. } => id.get(),
        _ => u64::MAX,
    });
    ops
}

fn create(kind: Kind) -> Vec<Op> {
    page(vec![Op::Create { id: id(ITEM), kind }, append(PAGE, ITEM)])
}

fn numeric() -> Vec<Op> {
    let mut props = StepperProps {
        max: 10.0,
        value_change: true,
        ..StepperProps::default()
    };
    *props.props.style = sized(20.0, 26.0);
    create(Kind::Stepper(Box::new(props)))
}

fn slider() -> Vec<Op> {
    let mut props = SliderProps {
        max: 100.0,
        step: 1.0,
        slide: true,
        ..SliderProps::default()
    };
    *props.props.style = sized(100.0, 30.0);
    create(Kind::Slider(Box::new(props)))
}

/// A date field with arrows in a button, as a `calendarOverlay` anchor is.
fn date() -> Vec<Op> {
    let mut props = StepperProps {
        date: Some(Box::new(DateMode { arrows: true })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        default_value: Some(20_000.0),
        value_change: true,
        ..StepperProps::default()
    };
    *props.props.style = Style::default();
    page(vec![
        view(ITEM, pressable(sized(200.0, 40.0))),
        append(PAGE, ITEM),
        Op::Create {
            id: id(CHILD),
            kind: Kind::Stepper(Box::new(props)),
        },
        append(ITEM, CHILD),
    ])
}

/// Text of 8.4-point glyphs in a field 200 points wide.
fn field(text: &str, multiline: bool) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut props = TextInputProps {
        default_value: text.into(),
        change_text: true,
        multiline: multiline
            .then(|| Multiline::new(dekto_core::InputEnter::default(), 3, None))
            .transpose()?,
        ..TextInputProps::default()
    };
    props.props.style.width = Some(points(200.0));
    Ok(create(Kind::TextInput(Box::new(props))))
}

fn button(node: u64, width: f64, height: f64) -> Op {
    view(
        node,
        Props {
            press: true,
            style: sized(width, height).into(),
            ..Props::default()
        },
    )
}

/// `ops` in a window that then went behind, with no event since.
fn behind(ops: Vec<Op>) -> Result<TestWindow, Box<dyn Error>> {
    let mut window = TestWindow::committed(ops)?;
    go_behind(&mut window);
    Ok(window)
}

fn go_behind(window: &mut TestWindow) {
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    window.take_events();
}

/// A first click at `at` that drags a little, the way a window that comes forward sees it:
/// the notice that it is key arrives while the button is down.
fn first_click(window: &mut TestWindow, at: Point<Pixels>, modifiers: Modifiers) {
    window.press_behind(at, modifiers);
    if comes_forward(modifiers) {
        window.activate();
    }
    window.drag(at + point(px(3.0), px(0.0)));
    window.release(at);
}

/// What a refused click must leave as it was, the events since included.
#[derive(Debug, PartialEq)]
struct State {
    focus: Option<NodeId>,
    events: Vec<Event>,
    pressed: Vec<NodeId>,
    text: Option<(NodeId, Range<usize>, String)>,
    field: Option<editing::Selection>,
    divider: bool,
}

fn state(window: &mut TestWindow) -> State {
    State {
        focus: window.focus_target(),
        events: window.take_events(),
        pressed: window.pressed(),
        text: window.read(|surface| surface.renderer.selected_text()),
        field: window.read_with(|surface, cx| {
            let edit = surface.tree(cx).edit_state(id(ITEM));
            edit.map(editing::EditState::selection)
        }),
        divider: dragging(window),
    }
}

/// Whether a split divider is being dragged.
fn dragging(window: &mut TestWindow) -> bool {
    window.read(|surface| surface.renderer.dragged_panes().is_some())
}

/// A first click at `at` that brings the window forward does nothing else.
fn refused(window: &mut TestWindow, at: Point<Pixels>, case: &str) {
    for modifiers in [PLAIN, COMMAND_SHIFT] {
        does_nothing(window, at, modifiers, case);
    }
}

fn does_nothing(window: &mut TestWindow, at: Point<Pixels>, modifiers: Modifiers, case: &str) {
    let before = state(window);
    assert_eq!(before.events, []);
    window.press_behind(at, modifiers);
    assert_eq!(state(window), before, "{case}: pressed, {modifiers:?}");
    go_behind(window);
    first_click(window, at, modifiers);
    assert_eq!(state(window), before, "{case}: clicked, {modifiers:?}");
    go_behind(window);
}

/// A click at `at` with Command alone held does something in the window `open` gives, and the
/// same thing in a window behind as in a key one.
fn command_acts(
    open: impl Fn() -> Result<TestWindow, Box<dyn Error>>,
    at: Point<Pixels>,
    case: &str,
) -> TestResult {
    let mut key = open()?;
    key.take_events();
    let idle = state(&mut key);
    key.press_with(at, 1, COMMAND, MouseButton::Left);
    let pressed = state(&mut key);
    assert_ne!(pressed, idle, "{case}: in a key window");
    key.release(at);
    let mut window = open()?;
    go_behind(&mut window);
    window.press_behind(at, COMMAND);
    assert_eq!(state(&mut window), pressed, "{case}: pressed");
    window.release(at);
    assert_eq!(state(&mut window), state(&mut key), "{case}: released");
    Ok(())
}

/// The nodes a first click at `at` pressed, once for each of a plain and a Command click.
fn presses(window: &mut TestWindow, at: Point<Pixels>) -> Vec<NodeId> {
    let mut pressed = Vec::new();
    for modifiers in [PLAIN, COMMAND] {
        first_click(window, at, modifiers);
        let events = window.take_events();
        let press = events.iter().filter(|event| event.kind == EventKind::Press);
        pressed.extend(press.map(|event| event.node));
        go_behind(window);
    }
    pressed
}

#[test]
fn a_first_click_steps_a_stepper_and_focuses_it() -> TestResult {
    for modifiers in [PLAIN, COMMAND] {
        let mut window = behind(numeric())?;
        let up = window.bounds(ITEM)?.origin + point(px(10.0), px(5.0));
        window.press_behind(up, modifiers);
        assert_eq!(window.stepper_value(ITEM), Some(1.0), "{modifiers:?}");
        assert_eq!(window.focus_target(), Some(id(ITEM)));
        assert!(window.pressed().contains(&id(ITEM)));
        window.release(up);
        assert!(window.pressed().is_empty());
        window.wake(1000);
        assert_eq!(window.stepper_value(ITEM), Some(1.0));
    }
    Ok(())
}

/// The window is told that it is key after the press: before the first repeat, between two,
/// or with Command held never.
#[test]
fn a_held_first_click_repeats_across_the_late_notice_of_the_key_window() -> TestResult {
    for notice in [Some(0), Some(2), None] {
        let mut window = behind(numeric())?;
        let up = window.bounds(ITEM)?.origin + point(px(10.0), px(5.0));
        window.press_behind(up, if notice.is_some() { PLAIN } else { COMMAND });
        for repeat in 0..4 {
            if notice == Some(repeat) {
                window.activate();
            }
            // Neither does a move or a commit that leaves the Stepper alone end the hold.
            window.drag(up + point(px(1.0), px(0.0)));
            window.commit(vec![hide(PAGE, false)])?;
            window.wake(if repeat == 0 { 500 } else { 100 });
            let value = window.stepper_value(ITEM);
            assert_eq!(value, Some(f64::from(repeat) + 2.0), "{notice:?}");
        }
        window.activate();
        window.cx.deactivate_window();
        window.wake(1000);
        assert!(window.pressed().is_empty());
        assert_eq!(window.stepper_value(ITEM), Some(5.0), "{notice:?}");
    }
    Ok(())
}

#[test]
fn a_slider_drag_a_first_click_began_lasts_until_the_window_goes_behind_again() -> TestResult {
    let value = |window: &mut TestWindow| {
        window.read_with(|surface, cx| {
            let node = surface.tree(cx).get(id(ITEM)).expect("the slider is live");
            match node.kind() {
                dekto_core::NodeKind::Element(Kind::Slider(slider)) => slider.state.value(),
                other => panic!("{other:?}"),
            }
        })
    };
    let mut window = behind(slider())?;
    let at = |x: f32| point(px(x), px(15.0));
    window.press_behind(at(20.0), PLAIN);
    let pressed = value(&mut window);
    assert!(pressed > 0.0);
    window.activate();
    window.drag(at(70.0));
    let dragged = value(&mut window);
    assert!(dragged > pressed);
    let ends = |window: &TestWindow| {
        let events = window.take_events();
        let ends = events
            .iter()
            .filter(|event| event.kind == EventKind::SlideEnd);
        ends.count()
    };
    assert_eq!(ends(&window), 0);
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(ends(&window), 1);
    window.drag(at(90.0));
    assert!((value(&mut window) - dragged).abs() < f64::EPSILON);
    Ok(())
}

#[test]
fn a_first_click_on_a_date_field_only_brings_the_window_forward() -> TestResult {
    let mut window = behind(date())?;
    let field = window.bounds(CHILD)?;
    let arrows = window
        .read_with(|surface, cx| {
            let tree = surface.tree(cx);
            surface.renderer.stepper_geometry(tree, id(CHILD))
        })
        .ok_or("the field has arrows")?
        .0;
    let y = field.center().y;
    for (part, x) in [
        ("text", field.left() + px(8.0)),
        ("gap", arrows.left() - px(1.0)),
        ("arrow", arrows.center().x),
    ] {
        refused(&mut window, point(x, y), part);
        assert_eq!(window.stepper_value(CHILD), Some(20_000.0));
        command_acts(|| TestWindow::committed(date()), point(x, y), part)?;
    }
    // The button round it is another control, and the next click is the field's.
    let beside = point(px(195.0), px(35.0));
    assert_eq!(presses(&mut window, beside), [id(ITEM); 2]);
    window.activate();
    window.click(point(field.left() + px(8.0), y));
    assert_eq!(window.focus_target(), Some(id(CHILD)));
    Ok(())
}

/// GPUI keeps its mark of a first click for the next primary press when the first had Control
/// held. By then the window is key, or behind again and the press has Command held: neither
/// is a first click.
#[test]
fn a_mark_left_by_a_control_click_is_no_first_click() -> TestResult {
    for comes_back in [true, false] {
        let mut window = behind(date())?;
        let at = window.bounds(CHILD)?.origin + point(px(8.0), px(8.0));
        window.press_behind(
            at,
            Modifiers {
                control: true,
                ..PLAIN
            },
        );
        window.activate();
        assert_eq!(window.focus_target(), None);
        if comes_back {
            window.press(at);
        } else {
            go_behind(&mut window);
            window.press_behind(at, COMMAND);
        }
        window.release(at);
        assert_eq!(window.focus_target(), Some(id(CHILD)), "{comes_back}");
    }
    Ok(())
}

/// `DateCalendar`'s Views, with a button after the calendar: a header with a button, and the
/// box its ring goes round, which reaches over the header and holds two days. `role` is the
/// group's; only a grid's makes it a calendar.
fn calendar(role: AccessibilityRole) -> Vec<Op> {
    let mut days = styled(sized(140.0, 108.0));
    days.focus_group = Some(FocusGroup::default());
    days.accessibility = Some(Box::new(Accessibility {
        role: Some(role),
        ..Accessibility::default()
    }));
    let mut frame = styled(Style {
        margin: Some(super::support::margins(
            [-40.0, 0.0, 0.0, 0.0]
                .map(|edge| dekto_core::Finite::new(edge).expect("a finite margin")),
        )),
        padding: Some([40.0, 0.0, 0.0, 0.0].map(number).into()),
        ..sized(140.0, 148.0)
    });
    frame.view = ViewDeclarations {
        focus_ring: true,
        ..ViewDeclarations::default()
    }
    .into();
    page(vec![
        view(BOX, styled(sized(140.0, 148.0))),
        append(PAGE, BOX),
        view(ITEM, styled(sized(140.0, 40.0))),
        append(BOX, ITEM),
        text(
            CHILD,
            Props {
                press: true,
                ..Props::default()
            },
        ),
        raw(RAW, "Next"),
        append(CHILD, RAW),
        append(ITEM, CHILD),
        view(FRAME, frame),
        append(BOX, FRAME),
        view(GRID, days),
        append(FRAME, GRID),
        view(
            DAY,
            Props {
                focusable: true.into(),
                ..pressable(sized(40.0, 18.0))
            },
        ),
        append(GRID, DAY),
        text(
            INNER,
            Props {
                press: true,
                ..Props::default()
            },
        ),
        raw(NEXT_RAW, "17"),
        append(INNER, NEXT_RAW),
        append(DAY, INNER),
        view(
            SECOND,
            Props {
                focusable: true.into(),
                ..pressable(sized(40.0, 18.0))
            },
        ),
        append(GRID, SECOND),
        button(NEXT, 60.0, 20.0),
        append(PAGE, NEXT),
    ])
}

#[test]
fn a_first_click_in_a_calendar_only_brings_the_window_forward() -> TestResult {
    let mut window = behind(calendar(AccessibilityRole::Grid))?;
    for (part, node) in [("header", CHILD), ("day", INNER)] {
        let at = window.bounds(node)?.origin + point(px(5.0), px(5.0));
        refused(&mut window, at, part);
    }
    let after = window.bounds(NEXT)?.center();
    assert_eq!(presses(&mut window, after), [id(NEXT); 2]);

    // The same Views are no calendar with another role: each button is a button.
    let mut window = behind(calendar(AccessibilityRole::RadioGroup))?;
    for node in [CHILD, INNER] {
        let at = window.bounds(node)?.origin + point(px(5.0), px(5.0));
        assert_eq!(presses(&mut window, at), [id(node); 2]);
    }
    Ok(())
}

/// `NSDatePicker` in a window that stays behind neither picks a day nor turns its month, and
/// takes the focus (desk-25): here the day that Tab enters the calendar on.
#[test]
fn a_command_click_behind_only_focuses_a_calendar() -> TestResult {
    let focus = |node| Event {
        node: id(node),
        kind: EventKind::Focus,
    };
    for (part, node) in [("header", CHILD), ("day", INNER), ("second day", SECOND)] {
        let mut window = behind(calendar(AccessibilityRole::Grid))?;
        let at = window.bounds(node)?.origin + point(px(5.0), px(5.0));
        first_click(&mut window, at, COMMAND);
        assert_eq!(window.take_events(), [focus(DAY)], "{part}");
        assert_eq!(window.focus_target(), Some(id(DAY)), "{part}");
        assert_eq!(window.pressed(), [], "{part}");
        // The focus stays on the day that has it.
        window.activate();
        let second = window.bounds(SECOND)?.center();
        window.click(second);
        go_behind(&mut window);
        does_nothing(&mut window, at, COMMAND, part);
        assert_eq!(window.focus_target(), Some(id(SECOND)), "{part}");
    }
    Ok(())
}

/// `ops` with a field after them that has the focus and marked text.
fn composing(ops: Vec<Op>) -> Result<TestWindow, Box<dyn Error>> {
    let mut window = TestWindow::committed(ops)?;
    let mut input = TextInputProps::default();
    input.props.style.width = Some(points(100.0));
    window.commit(vec![
        Op::Create {
            id: id(FIELD),
            kind: Kind::TextInput(Box::new(input)),
        },
        append(PAGE, FIELD),
    ])?;
    let field = window.bounds(FIELD)?.center();
    window.click(field);
    window.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "にほn", None, window, cx);
    });
    assert_eq!(composed(&mut window), Some(("にほn".into(), true)));
    Ok(window)
}

/// The text of [`composing`]'s field, and whether some of it is marked.
fn composed(window: &mut TestWindow) -> Option<(String, bool)> {
    window.read_with(|surface, cx| {
        let edit = surface.tree(cx).edit_state(id(FIELD));
        edit.map(|edit| (edit.text().to_owned(), edit.marked_range().is_some()))
    })
}

/// The Command-clicks that do nothing more still end a composition, as every press outside
/// the mark does. A first click that only brings the window forward leaves it alone.
#[test]
fn a_command_click_that_does_nothing_ends_a_composition() -> TestResult {
    let mut window = composing(calendar(AccessibilityRole::Grid))?;
    go_behind(&mut window);
    let day = window.bounds(SECOND)?.center();
    window.press_behind(day, PLAIN);
    assert_eq!(composed(&mut window), Some(("にほn".into(), true)));
    window.press_behind(day, COMMAND);
    assert_eq!(window.focus_target(), Some(id(DAY)));
    assert_eq!(composed(&mut window), Some(("にほn".into(), false)));

    let mut window = composing(columns(true)?)?;
    let title = window.bounds(INNER)?.center();
    window.press_with(title, 1, COMMAND, MouseButton::Left);
    assert_eq!(window.focus_target(), Some(id(FIELD)));
    assert_eq!(composed(&mut window), Some(("にほn".into(), false)));
    Ok(())
}

/// The press can come before GPUI's notice that the window is key. `AppKit` knows it by then,
/// and in a key window a Command-click picks the day.
#[test]
fn a_command_click_that_beats_the_notice_of_the_key_window_picks_a_day() -> TestResult {
    let mut window = behind(calendar(AccessibilityRole::Grid))?;
    let surface = window.entity.clone();
    surface.update(&mut window.cx, |surface, _| surface.is_key = |_| true);
    for node in [CHILD, INNER, SECOND] {
        let at = window.bounds(node)?.origin + point(px(5.0), px(5.0));
        window.press_behind(at, COMMAND);
        window.activate();
        window.release(at);
        let events = window.take_events();
        assert!(
            events.contains(&Event {
                node: id(node),
                kind: EventKind::Press,
            }),
            "{events:?}"
        );
        go_behind(&mut window);
    }
    Ok(())
}

/// Presses the field as a key window's would be and drags from `from` to `to`.
fn select(window: &mut TestWindow, from: Point<Pixels>, to: Point<Pixels>) {
    window.activate();
    window.press(from);
    window.drag(to);
    window.release(to);
}

#[test]
fn a_first_click_reaches_a_field_without_the_focus() -> TestResult {
    let mut window = behind(field("one two three", false)?)?;
    let at = window.bounds(ITEM)?.origin + point(px(30.0), px(8.0));
    window.press_behind(at, PLAIN);
    let clicked = state(&mut window);
    assert_eq!(clicked.focus, Some(id(ITEM)));
    let caret = clicked.field.ok_or("the field is live")?;
    assert!(caret.head.0 > 0 && caret.head == caret.anchor, "{caret:?}");
    window.activate();
    window.drag(at + point(px(40.0), px(0.0)));
    let dragged = state(&mut window).field.ok_or("the field is live")?;
    assert!(dragged.anchor == caret.anchor && dragged.head > caret.head);
    Ok(())
}

#[test]
fn a_first_click_in_a_text_view_is_taken_on_its_selection_only() -> TestResult {
    for multiline in [false, true] {
        let mut window = TestWindow::committed(field("one two three", multiline)?)?;
        let start = window.bounds(ITEM)?.origin + point(px(0.0), px(8.0));
        let at = |x: f32| start + point(px(x), px(0.0));
        if !multiline {
            let with_caret = || {
                let mut window = TestWindow::committed(field("one two three", false)?)?;
                window.click(at(30.0));
                Ok(window)
            };
            command_acts(with_caret, at(80.0), "a caret")?;
        }
        // A field with only a caret, then one with a selection.
        window.click(at(30.0));
        go_behind(&mut window);
        refused(&mut window, at(80.0), "a caret");
        refused(&mut window, at(30.0), "on the caret");
        select(&mut window, at(30.0), at(80.0));
        go_behind(&mut window);
        refused(&mut window, at(110.0), "after the selection");
        refused(&mut window, at(10.0), "before the selection");
        window.press_behind(at(60.0), PLAIN);
        let caret = state(&mut window).field.ok_or("the field is live")?;
        assert_eq!(caret.anchor, caret.head, "multiline: {multiline}");
    }
    // A multiline field's text is a text view without the focus too.
    let mut window = behind(field("one two three", true)?)?;
    let at = window.bounds(ITEM)?.origin + point(px(30.0), px(8.0));
    refused(&mut window, at, "no focus");
    Ok(())
}

/// `NSTextView` leaves its caret and its selection alone for a click with Command held, in a
/// key window too (desk-25), takes the focus, and selects what a drag covers.
#[test]
fn a_command_click_in_a_text_view_leaves_the_caret_and_the_selection() -> TestResult {
    let open = || TestWindow::committed(field("one two three", true)?);
    let start = open()?.bounds(ITEM)?.origin + point(px(0.0), px(8.0));
    let at = |x: f32| start + point(px(x), px(0.0));
    let mut plain = open()?;
    select(&mut plain, at(10.0), at(60.0));
    let covered = state(&mut plain).field.ok_or("the field is live")?;
    for key in [true, false] {
        let press = |window: &mut TestWindow, x: f32| {
            if key {
                window.press_with(at(x), 1, COMMAND, MouseButton::Left);
            } else {
                window.press_behind(at(x), COMMAND);
            }
        };
        for selects in [false, true] {
            let mut window = open()?;
            window.click(at(30.0));
            if selects {
                select(&mut window, at(30.0), at(80.0));
            }
            window.take_events();
            if !key {
                go_behind(&mut window);
            }
            let before = state(&mut window);
            for x in [10.0, 30.0, 60.0, 110.0] {
                press(&mut window, x);
                window.drag(at(x));
                assert_eq!(state(&mut window), before, "at {x}, key: {key}");
                window.release(at(x));
                assert_eq!(state(&mut window), before, "at {x}, key: {key}");
            }
            press(&mut window, 10.0);
            window.drag(at(60.0));
            assert_eq!(state(&mut window).field, Some(covered), "key: {key}");
            // Back where it began, the drag covers nothing.
            window.drag(at(10.0));
            let caret = state(&mut window).field.ok_or("the field is live")?;
            assert_eq!((caret.anchor, caret.head), (covered.anchor, covered.anchor));
            window.release(at(10.0));
        }
        let mut window = open()?;
        if !key {
            go_behind(&mut window);
        }
        let before = state(&mut window);
        press(&mut window, 30.0);
        let clicked = state(&mut window);
        assert_eq!(clicked.focus, Some(id(ITEM)), "key: {key}");
        assert_eq!(clicked.field, before.field, "key: {key}");
    }
    Ok(())
}

/// A place in the old text may lie past the end of the new one, so the drag goes on from the
/// caret that the edit left.
#[test]
fn an_edit_during_a_command_drag_in_a_text_view_drops_where_it_began() -> TestResult {
    let mut window = TestWindow::committed(field("one two three", true)?)?;
    let start = window.bounds(ITEM)?.origin + point(px(0.0), px(8.0));
    let at = |x: f32| start + point(px(x), px(0.0));
    window.click(at(10.0));
    window.key_with("a", COMMAND);
    window.press_with(at(110.0), 1, COMMAND, MouseButton::Left);
    window.key("backspace");
    let emptied = state(&mut window).field.ok_or("the field is live")?;
    assert_eq!((emptied.anchor.0, emptied.head.0), (0, 0));
    window.drag(at(60.0));
    assert_eq!(state(&mut window).field, Some(emptied));
    Ok(())
}

/// Two selectable Texts of one line, the second with a button after it.
fn labels() -> Vec<Op> {
    let selectable = || Props {
        selectable: true,
        ..Props::default()
    };
    page(vec![
        text(ITEM, selectable()),
        raw(RAW, "One line of words"),
        append(ITEM, RAW),
        append(PAGE, ITEM),
        text(NEXT, selectable()),
        raw(NEXT_RAW, "Another line of words"),
        append(NEXT, NEXT_RAW),
        append(PAGE, NEXT),
        button(CHILD, 60.0, 20.0),
        append(PAGE, CHILD),
    ])
}

#[test]
fn a_first_click_in_selectable_text_is_refused_while_it_answers_the_keyboard() -> TestResult {
    let mut window = TestWindow::committed(labels())?;
    let first = window.bounds(ITEM)?.origin + point(px(0.0), px(8.0));
    let other = window.bounds(NEXT)?.origin + point(px(30.0), px(8.0));
    let at = |x: f32| first + point(px(x), px(0.0));
    select(&mut window, at(20.0), at(60.0));
    go_behind(&mut window);
    let selected = state(&mut window).text.ok_or("the drag selected text")?;
    assert_eq!(selected.0, id(ITEM));
    assert!(!selected.1.is_empty());
    refused(&mut window, at(90.0), "beside the selection");
    let with_selection = || {
        let mut window = TestWindow::committed(labels())?;
        select(&mut window, at(20.0), at(60.0));
        Ok(window)
    };
    command_acts(with_selection, at(90.0), "beside the selection")?;
    // The other Text does not answer the keyboard, so it takes the click.
    window.press_behind(other, PLAIN);
    assert_eq!(state(&mut window).text.map(|text| text.0), Some(id(NEXT)));
    window.release(other);

    select(&mut window, at(20.0), at(60.0));
    go_behind(&mut window);
    window.press_behind(at(40.0), PLAIN);
    let caret = state(&mut window).text.ok_or("the Text has the caret")?;
    assert!(caret.0 == id(ITEM) && caret.1.is_empty(), "{caret:?}");
    Ok(())
}

#[test]
fn a_first_click_on_no_control_keeps_the_text_selection() -> TestResult {
    let mut ops = labels();
    let disabled = Props {
        accessibility: Some(Box::new(Accessibility {
            role: Some(AccessibilityRole::Button),
            state: dekto_core::AccessibilityState {
                disabled: true,
                ..Default::default()
            },
            ..Accessibility::default()
        })),
        style: sized(60.0, 20.0).into(),
        ..Props::default()
    };
    let menu = Props {
        context_menu: true,
        style: sized(60.0, 20.0).into(),
        ..Props::default()
    };
    ops.extend([
        view(FRAME, disabled),
        append(PAGE, FRAME),
        view(GRID, menu),
        append(PAGE, GRID),
    ]);
    let mut window = TestWindow::committed(ops)?;
    let start = window.bounds(ITEM)?.origin + point(px(20.0), px(8.0));
    let empty = point(px(300.0), px(250.0));
    select(&mut window, start, start + point(px(40.0), px(0.0)));
    go_behind(&mut window);
    refused(&mut window, empty, "an empty place");
    let (disabled, menu) = (window.bounds(FRAME)?, window.bounds(GRID)?);
    refused(&mut window, disabled.center(), "a disabled button");
    refused(
        &mut window,
        menu.center(),
        "a View with a context menu only",
    );
    // One that leaves the window behind keeps it too: in AppKit a view that does not accept
    // the first responder leaves the label's field editor alone.
    for (case, place) in [
        ("an empty place", empty),
        ("a disabled button", disabled.center()),
        ("a View with a context menu only", menu.center()),
    ] {
        does_nothing(&mut window, place, COMMAND, case);
    }
    assert!(state(&mut window).text.is_some());
    // One in a key window clears it, also when the window has not been told yet.
    let surface = window.entity.clone();
    surface.update(&mut window.cx, |surface, _| surface.is_key = |_| true);
    window.press_behind(empty, COMMAND);
    assert_eq!(state(&mut window).text, None);
    for modifiers in [PLAIN, COMMAND] {
        select(&mut window, start, start + point(px(40.0), px(0.0)));
        assert!(state(&mut window).text.is_some());
        window.press_with(empty, 1, modifiers, MouseButton::Left);
        assert_eq!(state(&mut window).text, None, "{modifiers:?}");
        window.release(empty);
    }
    Ok(())
}

/// A header of two 100-point columns, the first one's title a button, over a body without
/// rows; a table unless `table` is false.
fn columns(table: bool) -> Result<Vec<Op>, Box<dyn Error>> {
    let declared = |view: ViewDeclarations, style: Style| Props {
        view: view.into(),
        style: style.into(),
        ..Props::default()
    };
    let pane = || -> Result<Props, Box<dyn Error>> {
        Ok(declared(
            ViewDeclarations {
                split_pane: Some(SplitPane {
                    default_size: Some(NonNegative::new(100.0)?),
                    ..SplitPane::default()
                }),
                ..ViewDeclarations::default()
            },
            Style::default(),
        ))
    };
    Ok(page(vec![
        view(
            BOX,
            declared(
                ViewDeclarations {
                    table: table.then_some(Table { alternating: false }),
                    ..ViewDeclarations::default()
                },
                sized(201.0, 100.0),
            ),
        ),
        append(PAGE, BOX),
        view(
            ITEM,
            declared(
                ViewDeclarations {
                    split: Some(Split {
                        direction: Direction::Row,
                        thickness: SplitThickness::new(1.0)?,
                        ..Split::default()
                    }),
                    ..ViewDeclarations::default()
                },
                sized(201.0, 28.0),
            ),
        ),
        append(BOX, ITEM),
        view(CHILD, pane()?),
        append(ITEM, CHILD),
        view(NEXT, pane()?),
        append(ITEM, NEXT),
        button(INNER, 100.0, 28.0),
        append(CHILD, INNER),
        view(
            GRID,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: false,
                    selection: None,
                    row_metadata: ListMetadata::default(),
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: None,
                    stick_to_end: false,
                })),
                style: sized(201.0, 72.0).into(),
                ..Props::default()
            },
        ),
        append(BOX, GRID),
    ]))
}

#[test]
fn a_first_click_on_a_column_title_only_brings_the_window_forward() -> TestResult {
    let title = point(px(40.0), px(10.0));
    let mut window = behind(columns(true)?)?;
    refused(&mut window, title, "a column's title");
    refused(
        &mut window,
        point(px(140.0), px(10.0)),
        "a title that sorts nothing",
    );
    // The same button in a split view that is no table's header is a button.
    let mut window = behind(columns(false)?)?;
    assert_eq!(presses(&mut window, title), [id(INNER); 2]);
    Ok(())
}

/// `NSTableHeaderView` sorts nothing for a click with Command held, in a key window either
/// (desk-25), and neither takes the focus nor a text selection. Its edges still resize.
#[test]
fn a_command_click_on_a_column_title_does_nothing_in_any_window() -> TestResult {
    let at = |x: f32| point(px(x), px(10.0));
    let sorts = |window: &TestWindow| {
        let events = window.take_events();
        let press = events.iter().filter(|event| event.kind == EventKind::Press);
        press.count()
    };
    let mut window = TestWindow::committed(columns(true)?)?;
    window.take_events();
    for key in [true, false] {
        if !key {
            go_behind(&mut window);
        }
        for (case, x) in [("sorts", 40.0), ("sorts nothing", 140.0)] {
            let before = state(&mut window);
            window.press_with(at(x), 1, COMMAND, MouseButton::Left);
            assert_eq!(state(&mut window), before, "{case}: pressed, key: {key}");
            window.release(at(x));
            assert_eq!(state(&mut window), before, "{case}: released, key: {key}");
        }
        window.press_with(at(100.5), 1, COMMAND, MouseButton::Left);
        assert!(dragging(&mut window), "key: {key}");
        window.release(at(100.5));
        window.take_events();
    }
    // The next click without it sorts, and so does one with it in a header that is no table's.
    window.activate();
    window.click(at(40.0));
    assert_eq!(sorts(&window), 1);
    let mut window = TestWindow::committed(columns(false)?)?;
    window.press_with(at(40.0), 1, COMMAND, MouseButton::Left);
    window.release(at(40.0));
    assert_eq!(sorts(&window), 1);
    Ok(())
}

#[test]
fn a_first_click_drags_a_split_divider_and_not_a_columns() -> TestResult {
    let divider = point(px(100.5), px(10.0));
    for table in [true, false] {
        let mut window = behind(columns(table)?)?;
        for (modifiers, drags) in [(PLAIN, !table), (COMMAND_SHIFT, !table), (COMMAND, true)] {
            window.press_behind(divider, modifiers);
            assert_eq!(dragging(&mut window), drags, "table {table}, {modifiers:?}");
            window.release(divider);
        }
    }
    // The drag outlives the late notice, and ends when the window goes behind again.
    let mut window = behind(columns(false)?)?;
    window.press_behind(divider, PLAIN);
    window.activate();
    assert!(dragging(&mut window));
    go_behind(&mut window);
    assert!(!dragging(&mut window));
    Ok(())
}

#[test]
fn a_first_click_presses_a_button_and_a_link() -> TestResult {
    let link = page(vec![
        text(ITEM, Props::default()),
        append(PAGE, ITEM),
        text(
            CHILD,
            Props {
                press: true,
                ..Props::default()
            },
        ),
        raw(RAW, "A link"),
        append(CHILD, RAW),
        append(ITEM, CHILD),
    ]);
    let button = page(vec![button(ITEM, 60.0, 20.0), append(PAGE, ITEM)]);
    for (ops, target) in [(button, ITEM), (link, CHILD)] {
        let mut window = behind(ops)?;
        assert_eq!(
            presses(&mut window, point(px(10.0), px(8.0))),
            [id(target); 2]
        );
    }
    Ok(())
}

#[test]
fn a_first_click_behind_an_open_sheet_does_nothing() -> TestResult {
    for mut ops in [numeric(), slider(), date(), field("one two", false)?] {
        ops.extend([
            view(
                SHEET,
                Props {
                    style: sized(40.0, 40.0).into(),
                    ..sheet(true)
                },
            ),
            append(0, SHEET),
        ]);
        let mut window = behind(ops)?;
        let value = window.stepper_value(ITEM);
        let at = window.bounds(ITEM)?.origin + point(px(10.0), px(8.0));
        refused(&mut window, at, "behind a sheet");
        does_nothing(&mut window, at, COMMAND, "behind a sheet");
        assert_eq!(window.stepper_value(ITEM), value);
    }
    Ok(())
}
