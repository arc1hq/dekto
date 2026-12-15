//! `focusable: "keyboard"` (HUE-1): Tab, a focus request and assistive technology reach the
//! node, and a press on it leaves the focus where it is. The sheet, combobox popup,
//! composition and assistive press cases live beside the tests of those.
#![cfg(feature = "test-support")]

use super::{fixtures::*, *};
use crate::headless::Headless;
use dekto_core::{
    DateMode, Focusable, ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata,
    ListRowsRequest, ListRun, ListSplice, Modifiers, Patch, PropsPatch, SelectionConfig,
    SelectionHighlight, SelectionMode, SliderProps, StepperProps, TextInputProps,
};

const FIELD: u64 = 65_536;
const BUTTON: u64 = 65_537;
const TITLE: u64 = 65_538;

/// Inside the field's row of `form`, its button's title and the button beside the title.
const ON_FIELD: (f32, f32) = (100.0, 15.0);
const ON_TITLE: (f32, f32) = (10.0, 45.0);
const ON_BUTTON: (f32, f32) = (90.0, 45.0);

fn mounted(ops: Vec<Op>) -> Result<Headless, Box<dyn Error>> {
    let mut native = Headless::new()?;
    apply(&mut native, ops)?;
    native.take_events();
    Ok(native)
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.render_pass();
    Ok(())
}

fn field(node: u64, focusable: Focusable) -> Op {
    let mut input = TextInputProps::default();
    *input.props.style = sized(200.0, 30.0);
    input.props.focusable = focusable;
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(input)),
    }
}

fn button(focusable: Focusable) -> Props {
    Props {
        focusable,
        ..pressable(sized(100.0, 30.0))
    }
}

/// A field, and under it a button whose title has a hit region of its own.
fn form(focusable: Focusable) -> Vec<Op> {
    vec![
        field(FIELD, Focusable::Yes),
        append(0, FIELD),
        view(BUTTON, button(focusable)),
        append(0, BUTTON),
        view(
            TITLE,
            Props {
                hover_style: background([1, 2, 3, 255].into()).into(),
                ..styled(sized(50.0, 30.0))
            },
        ),
        append(BUTTON, TITLE),
    ]
}

fn click(native: &mut Headless, position: (f32, f32)) {
    native.press_down(position);
    native.release(position);
}

fn key(native: &mut Headless, name: &str) {
    for down in [true, false] {
        native.key(name, Modifiers::default(), down, false);
    }
}

/// The focus, blur and press events since the last call, in order.
fn taken(native: &mut Headless) -> Vec<(NodeId, EventKind)> {
    native
        .take_events()
        .into_iter()
        .map(|event| (event.node, event.kind))
        .filter(|(_, kind)| matches!(kind, EventKind::Focus | EventKind::Blur | EventKind::Press))
        .collect()
}

#[test]
fn a_click_presses_the_button_and_the_field_keeps_focus_and_keys() -> TestResult {
    let mut native = mounted(form(Focusable::Keyboard))?;
    click(&mut native, ON_FIELD);
    assert_eq!(taken(&mut native), [(id(FIELD), EventKind::Focus)]);
    for position in [ON_BUTTON, ON_TITLE] {
        click(&mut native, position);
        assert_eq!(taken(&mut native), [(id(BUTTON), EventKind::Press)]);
        assert_eq!(native.blocking_test_focus(), Some(id(FIELD)));
        // Space types into the field instead of pressing the button again.
        key(&mut native, "space");
        assert_eq!(taken(&mut native), []);
    }
    // With no focus to keep, the click gives the button none either.
    let mut native = mounted(form(Focusable::Keyboard))?;
    click(&mut native, ON_BUTTON);
    assert_eq!(taken(&mut native), [(id(BUTTON), EventKind::Press)]);
    assert_eq!(native.blocking_test_focus(), None);
    Ok(())
}

#[test]
fn tab_and_a_focus_request_reach_the_button_and_enter_presses_it() -> TestResult {
    let mut native = mounted(form(Focusable::Keyboard))?;
    key(&mut native, "tab");
    key(&mut native, "tab");
    key(&mut native, "enter");
    assert_eq!(
        taken(&mut native),
        [
            (id(FIELD), EventKind::Focus),
            (id(FIELD), EventKind::Blur),
            (id(BUTTON), EventKind::Focus),
            (id(BUTTON), EventKind::Press),
        ]
    );
    apply(&mut native, vec![focus(FIELD, true)])?;
    apply(&mut native, vec![focus(BUTTON, true)])?;
    assert_eq!(native.blocking_test_focus(), Some(id(BUTTON)));
    Ok(())
}

#[test]
fn a_click_on_a_button_in_a_focusable_row_does_not_focus_the_row() -> TestResult {
    const ROW: u64 = 65_536;
    let mut native = mounted(vec![
        view(
            ROW,
            Props {
                focusable: Focusable::Yes,
                ..styled(sized(200.0, 60.0))
            },
        ),
        append(0, ROW),
        view(BUTTON, button(Focusable::Keyboard)),
        append(ROW, BUTTON),
    ])?;
    click(&mut native, (50.0, 15.0));
    assert_eq!(taken(&mut native), [(id(BUTTON), EventKind::Press)]);
    click(&mut native, (150.0, 45.0));
    assert_eq!(taken(&mut native), [(id(ROW), EventKind::Focus)]);
    Ok(())
}

#[test]
fn a_selectable_list_takes_no_focus_for_a_press_on_a_keyboard_only_node_in_its_row() -> TestResult {
    const LIST: u64 = 65_537;
    const ROWS: [u64; 2] = [65_538, 65_539];
    const INSIDE: u64 = 65_540;
    let mut ops = vec![
        field(FIELD, Focusable::Yes),
        append(0, FIELD),
        view(
            LIST,
            Props {
                focusable: Focusable::Yes,
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: false,
                    selection: Some(SelectionConfig {
                        mode: SelectionMode::Single,
                        allow_empty: true,
                        highlight: SelectionHighlight::Native,
                    }),
                    row_metadata: ListMetadata::default(),
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(30.0)?),
                    overscan: None,
                    stick_to_end: false,
                })),
                ..styled(sized(200.0, 60.0))
            },
        ),
        append(0, LIST),
        Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            2,
            vec![ListRun { start: 0, count: 2 }].into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 2,
            }]
            .into(),
        )?)),
    ];
    for row in ROWS {
        ops.extend([view(row, Props::default()), append(LIST, row)]);
    }
    ops.extend([
        view(
            INSIDE,
            Props {
                focusable: Focusable::Keyboard,
                ..styled(sized(50.0, 30.0))
            },
        ),
        append(ROWS[0], INSIDE),
    ]);
    let mut native = mounted(ops)?;
    click(&mut native, ON_FIELD);
    native.take_events();
    // The press selects the row, as one anywhere in it does, and the field stays focused.
    click(&mut native, (25.0, 45.0));
    let events = native.take_events();
    assert!(
        matches!(&events[..], [Event { node, kind: EventKind::SelectionChange(_) }] if *node == id(LIST)),
        "{events:?}"
    );
    click(&mut native, (25.0, 75.0));
    assert_eq!(
        taken(&mut native),
        [(id(FIELD), EventKind::Blur), (id(LIST), EventKind::Focus)]
    );
    Ok(())
}

#[test]
fn selecting_text_in_a_keyboard_only_view_still_takes_the_focus_from_a_field() -> TestResult {
    const LABEL: u64 = 65_538;
    const LETTERS: u64 = 65_539;
    let mut native = mounted(vec![
        field(FIELD, Focusable::Yes),
        append(0, FIELD),
        // Without `press`, which would win over the selection.
        view(
            BUTTON,
            Props {
                focusable: Focusable::Keyboard,
                ..styled(sized(200.0, 30.0))
            },
        ),
        append(0, BUTTON),
        text(
            LABEL,
            Props {
                selectable: true,
                ..Props::default()
            },
        ),
        append(BUTTON, LABEL),
        raw(LETTERS, "selectable"),
        append(LABEL, LETTERS),
    ])?;
    click(&mut native, ON_FIELD);
    native.take_events();
    click(&mut native, (10.0, 35.0));
    assert_eq!(taken(&mut native), [(id(FIELD), EventKind::Blur)]);
    Ok(())
}

#[test]
fn every_leaf_kind_takes_the_value_and_a_press_on_one_moves_no_focus() -> TestResult {
    const SLIDER: u64 = 65_537;
    const NUMBER: u64 = 65_538;
    const DATE: u64 = 65_539;
    let common = || Props {
        focusable: Focusable::Keyboard,
        ..styled(sized(200.0, 30.0))
    };
    let stepper = |date| StepperProps {
        props: common(),
        date,
        ..StepperProps::default()
    };
    let date = StepperProps {
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        ..stepper(Some(Box::new(DateMode { arrows: true })))
    };
    let mut native = mounted(vec![
        field(FIELD, Focusable::Keyboard),
        append(0, FIELD),
        Op::Create {
            id: id(SLIDER),
            kind: Kind::Slider(Box::new(SliderProps {
                props: common(),
                ..SliderProps::default()
            })),
        },
        append(0, SLIDER),
        Op::Create {
            id: id(NUMBER),
            kind: Kind::Stepper(Box::new(stepper(None))),
        },
        append(0, NUMBER),
        Op::Create {
            id: id(DATE),
            kind: Kind::Stepper(Box::new(date)),
        },
        append(0, DATE),
    ])?;
    for x in [5.0, 100.0, 195.0] {
        for y in [15.0, 45.0, 75.0, 105.0] {
            click(&mut native, (x, y));
            assert_eq!(taken(&mut native), [], "({x}, {y})");
            assert_eq!(native.blocking_test_focus(), None);
        }
    }
    for node in [FIELD, SLIDER, NUMBER] {
        key(&mut native, "tab");
        assert_eq!(native.blocking_test_focus(), Some(id(node)));
    }
    Ok(())
}

#[test]
fn a_patch_changes_what_a_press_does_without_moving_the_focus() -> TestResult {
    let set = |focusable| {
        vec![patch(
            BUTTON,
            PropsPatch {
                focusable: Patch::Set(focusable),
                ..PropsPatch::default()
            },
        )]
    };
    let mut native = mounted(form(Focusable::Yes))?;
    click(&mut native, ON_BUTTON);
    assert_eq!(native.blocking_test_focus(), Some(id(BUTTON)));
    native.take_events();
    apply(&mut native, set(Focusable::Keyboard))?;
    assert_eq!(native.blocking_test_focus(), Some(id(BUTTON)));
    click(&mut native, ON_FIELD);
    native.take_events();
    click(&mut native, ON_BUTTON);
    assert_eq!(taken(&mut native), [(id(BUTTON), EventKind::Press)]);
    apply(&mut native, set(Focusable::Yes))?;
    assert_eq!(native.blocking_test_focus(), Some(id(FIELD)));
    click(&mut native, ON_BUTTON);
    assert_eq!(
        taken(&mut native),
        [
            (id(FIELD), EventKind::Blur),
            (id(BUTTON), EventKind::Focus),
            (id(BUTTON), EventKind::Press),
        ]
    );
    apply(&mut native, set(Focusable::No))?;
    assert_eq!(taken(&mut native), [(id(BUTTON), EventKind::Blur)]);
    Ok(())
}
