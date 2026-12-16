//! A selectable list answers keys and presses in the window a commit moves it to.
use super::*;
use dekto_core::{
    Color, Combobox, DisclosureAction, Layer, NonNegative, OutlineRow, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, SelectionConfig,
    SelectionHighlight, SelectionMode, TextInputProps,
};

/// What a selected row's overlay paints.
const SELECTED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

/// Selectable outline `OUTER` in the main window: ten rows, of which the first three are
/// mounted and can expand.
fn selectable_list() -> Vec<Op> {
    let config = ListConfig {
        outline: true,
        selection: Some(SelectionConfig {
            mode: SelectionMode::Single,
            allow_empty: true,
            highlight: SelectionHighlight::None,
        }),
        ..windowed(false)
    };
    let mut ops = vec![
        open_window(),
        view(
            OUTER,
            Props {
                focusable: true.into(),
                list: Some(Box::new(config)),
                ..styled(list_style())
            },
        ),
        append(0, OUTER),
    ];
    for row in OUTER + 1..=OUTER + 3 {
        let collapsed = OutlineRow::new(1, true, false).expect("a collapsed row");
        ops.extend([
            view(
                row,
                Props {
                    view: ViewDeclarations {
                        outline_row: Some(collapsed),
                        selected_style: fixtures::background(SELECTED).into(),
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    ..percent(50.0)
                },
            ),
            append(OUTER, row),
        ]);
    }
    ops.push(rows(OUTER, 1, 3, 0, 10));
    ops
}

#[track_caller]
fn assert_cursor(window: &mut TestWindow, cursor: u32) {
    let selected = window.read_with(|surface, cx| {
        let selection = surface.tree(cx).list_selection(id(OUTER));
        selection.expect("a selectable list").cursor()
    });
    assert_eq!(selected, Some(cursor));
}

/// What the rows of an outline asked for since the last call: the row and the action.
fn disclosures(window: &mut TestWindow) -> Vec<(u32, DisclosureAction)> {
    let events = window.take_events().into_iter();
    events
        .filter_map(|event| match event.kind {
            EventKind::Disclosure(asked) => Some((asked.index(), asked.action)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_selectable_list_takes_keys_in_another_window() {
    let mut main = TestWindow::committed(selectable_list()).expect("accepted");
    main.commit(move_to(0, WINDOW, OUTER).to_vec())
        .expect("accepted");
    let mut beside = main.beside(WINDOW);
    beside.activate();
    beside.key("tab");
    beside.key("down");
    assert_cursor(&mut beside, 0);
    beside.click((60.0, 50.0));
    assert_cursor(&mut beside, 2);
    beside.take_events();
    beside.key("right");
    assert_eq!(disclosures(&mut beside), [(2, DisclosureAction::Right)]);
    // And back, with rows its first window never counted.
    let mut ops = move_to(WINDOW, 0, OUTER).to_vec();
    ops.push(rows(OUTER, 2, 3, 10, 4));
    main.commit(ops).expect("accepted");
    main.activate();
    main.click((60.0, 50.0));
    main.key("down");
    assert_cursor(&mut main, 3);
}

#[test]
fn a_first_click_selects_an_outline_row_in_the_window_behind() {
    let mut main = TestWindow::committed(selectable_list()).expect("accepted");
    main.beside(WINDOW).activate();
    main.take_events();
    let at = (60.0, 50.0);
    main.press_behind(at, Modifiers::default());
    assert_cursor(&mut main, 2);
    assert_eq!(main.focus_target(), Some(id(OUTER)));
    main.activate();
    main.release(at);
    main.key("down");
    assert_cursor(&mut main, 3);
}

#[test]
fn an_outline_row_keeps_its_declaration_in_another_window() {
    let mut main = TestWindow::committed(selectable_list()).expect("accepted");
    main.commit(move_to(0, WINDOW, OUTER).to_vec())
        .expect("accepted");
    let mut beside = main.beside(WINDOW);
    beside.activate();
    beside.click((60.0, 50.0));
    beside.take_events();
    beside.key("left");
    assert_eq!(disclosures(&mut beside), [], "a collapsed row at the top");
    beside.click((10.0, 50.0));
    assert_eq!(disclosures(&mut beside), [(2, DisclosureAction::Expand)]);
}

#[test]
fn a_selected_row_keeps_its_style_in_another_window() {
    let mut main = TestWindow::committed(selectable_list()).expect("accepted");
    main.activate();
    main.click((60.0, 30.0));
    let fill = Some(crate::style::color(SELECTED));
    assert_eq!(main.fill(OUTER + 2), fill);
    main.commit(move_to(0, WINDOW, OUTER).to_vec())
        .expect("accepted");
    let mut beside = main.beside(WINDOW);
    beside.activate();
    assert_eq!(beside.fill(OUTER + 2), None, "no focus in the list yet");
    beside.key("tab");
    assert_eq!(beside.fill(OUTER + 2), fill);
}

#[test]
fn a_combobox_takes_a_list_from_another_window() {
    const FIELD: u64 = 65_610;
    const POPUP: u64 = 65_611;
    let mut main = TestWindow::committed(selectable_list()).expect("accepted");
    let popup = PopoverLayer {
        anchor: PopoverAnchor::Node(id(FIELD)),
        navigation: PopoverNavigation::None,
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        initial_focus: PopoverInitialFocus::First,
    };
    let mut ops = vec![
        Op::Create {
            id: id(FIELD),
            kind: Kind::TextInput(Box::new(TextInputProps {
                combobox: Some(Box::new(Combobox {
                    list: Some(id(OUTER)),
                    button: None,
                })),
                props: percent(50.0),
                ..TextInputProps::default()
            })),
        },
        append(WINDOW, FIELD),
        view(
            POPUP,
            Props {
                view: Layer::Popover(popup).into(),
                ..Props::default()
            },
        ),
        append(WINDOW, POPUP),
    ];
    ops.extend(move_to(0, POPUP, OUTER));
    main.commit(ops).expect("accepted");
    let mut beside = main.beside(WINDOW);
    beside.activate();
    beside.click((10.0, 10.0));
    beside.redraw();
    let row = beside.painted(OUTER + 2).expect("the popup shows its rows");
    beside.press(row.center());
    assert_cursor(&mut beside, 1);
}
