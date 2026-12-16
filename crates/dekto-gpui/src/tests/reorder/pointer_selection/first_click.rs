//! The first click on a row in a window behind. `AppKit` makes the window key and then gives
//! it the click; the surface hears the click first.
use super::*;
use dekto_core::SheetLayer;

const SHIFT: Modifiers = Modifiers {
    shift: true,
    control: false,
    alt: false,
    platform: false,
    function: false,
};

const COMMAND: Modifiers = Modifiers {
    platform: true,
    shift: false,
    control: false,
    alt: false,
    function: false,
};

/// Four rows that take no focus themselves in a list that does, as a `List` is.
fn plain_rows(reorder: bool) -> Result<Window, Box<dyn Error>> {
    let mut window = selectable(SelectionMode::Multiple, true, reorder)?;
    let focusable = |node, focusable: bool| {
        patch(
            node,
            PropsPatch {
                focusable: Patch::Set(focusable.into()),
                ..PropsPatch::default()
            },
        )
    };
    let mut ops: Vec<_> = (0..4).map(|index| focusable(row(index), false)).collect();
    ops.push(focusable(LIST, true));
    window.commit(ops)?;
    Ok(window)
}

/// Rows 0 and 1 of four are selected and the view after the list has the focus, then the
/// window goes behind.
fn behind(reorder: bool) -> Result<Window, Box<dyn Error>> {
    let mut window = plain_rows(reorder)?;
    click(&mut window, 0, Modifiers::default())?;
    click(&mut window, 1, SHIFT)?;
    let after = window.bounds(AFTER)?.center();
    window.click(after);
    assert_eq!(window.focus_target(), Some(id(AFTER)));
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    window.take_events();
    Ok(window)
}

/// The first press on row `index` of a window behind.
fn first_press(
    window: &mut Window,
    index: u16,
    modifiers: Modifiers,
) -> Result<Point<Pixels>, Box<dyn Error>> {
    let at = window.list(f32::from(index) * 20.0 + 5.0)?;
    window.press_behind(at, modifiers);
    Ok(at)
}

fn only(start: u32) -> [SelectionRange; 1] {
    [SelectionRange { start, count: 1 }]
}

#[test]
fn a_first_click_selects_its_row_and_focuses_the_list() -> TestResult {
    let mut window = plain_rows(false)?;
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    let at = first_press(&mut window, 2, Modifiers::default())?;
    assert_eq!(selected(&mut window), only(2));
    assert_eq!(window.focus_target(), Some(id(LIST)));
    window.activate();
    window.release(at);
    assert_eq!(selected(&mut window), only(2));
    assert_eq!(window.focus_target(), Some(id(LIST)));
    Ok(())
}

#[test]
fn a_first_click_with_shift_extends_and_on_no_row_clears() -> TestResult {
    let mut window = behind(false)?;
    first_press(&mut window, 3, SHIFT)?;
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 4 }]
    );
    let mut window = behind(false)?;
    first_press(&mut window, 4, Modifiers::default())?;
    assert!(selected(&mut window).is_empty());
    Ok(())
}

#[test]
fn a_first_click_on_one_of_several_selected_rows_keeps_it_alone() -> TestResult {
    for key_before_release in [false, true] {
        let mut window = behind(true)?;
        let at = first_press(&mut window, 1, Modifiers::default())?;
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 0, count: 2 }]
        );
        if key_before_release {
            window.activate();
        }
        window.release(at);
        assert_eq!(selected(&mut window), only(1));
    }
    Ok(())
}

#[test]
fn a_first_click_with_command_selects_only_its_row_and_the_window_stays_behind() -> TestResult {
    let mut window = behind(true)?;
    // A selected row stays, and so do the others.
    let at = first_press(&mut window, 1, COMMAND)?;
    window.release(at);
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 2 }]
    );
    let at = first_press(&mut window, 3, COMMAND)?;
    assert_eq!(selected(&mut window), only(3));
    assert_eq!(window.probe(), None);
    window.release(at);
    // Nothing is selected on no row, and nothing cleared.
    let at = first_press(&mut window, 4, COMMAND)?;
    window.release(at);
    assert_eq!(selected(&mut window), only(3));
    Ok(())
}

#[test]
fn a_first_click_with_control_and_a_press_that_is_no_first_one_select_nothing() -> TestResult {
    let mut window = behind(false)?;
    first_press(
        &mut window,
        3,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    )?;
    down(&mut window, 65.0, Modifiers::default(), 1)?;
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 2 }]
    );
    Ok(())
}

#[test]
fn a_first_press_drags_its_row() -> TestResult {
    for key_before_move in [false, true] {
        let mut window = behind(true)?;
        first_press(&mut window, 2, Modifiers::default())?;
        assert_eq!(window.probe(), Some(ReorderProbe::ARMED));
        if key_before_move {
            window.activate();
        }
        let end = window.list(5.0)?;
        window.drag(end);
        window.release(end);
        assert_eq!(
            reorders(&window.take_events()),
            [moved(row(2), 2, 0)],
            "key before the move: {key_before_move}"
        );
    }
    Ok(())
}

#[test]
fn a_window_that_goes_behind_ends_a_press_a_first_click_began() -> TestResult {
    let mut window = behind(true)?;
    let at = first_press(&mut window, 1, Modifiers::default())?;
    window.activate();
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(window.probe(), None);
    window.release(at);
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 2 }]
    );
    Ok(())
}

#[test]
fn a_first_click_behind_an_open_sheet_does_nothing() -> TestResult {
    for modifiers in [Modifiers::default(), COMMAND] {
        let mut window = behind(true)?;
        window.commit(vec![
            view(
                LAYER,
                Props {
                    view: Layer::Sheet(SheetLayer { open: true }).into(),
                    style: sized(40.0, 40.0).into(),
                    ..Props::default()
                },
            ),
            append(0, LAYER),
        ])?;
        let focused = window.focus_target();
        let at = first_press(&mut window, 3, modifiers)?;
        assert_eq!(window.probe(), None);
        window.activate();
        window.release(at);
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 0, count: 2 }]
        );
        assert_eq!(window.focus_target(), focused);
    }
    Ok(())
}
