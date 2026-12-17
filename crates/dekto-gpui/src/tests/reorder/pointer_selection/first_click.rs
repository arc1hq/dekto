//! The first click on a row in a window behind. `AppKit` makes the window key and then gives
//! it the click; the surface hears the click first. With Command alone held `AppKit` gives it
//! the click too and leaves the window behind.
use super::*;
use crate::tests::support::comes_forward;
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

/// Every selected row.
fn rows(window: &mut Window) -> Vec<u32> {
    selected(window)
        .iter()
        .flat_map(|range| range.start..range.start + range.count)
        .collect()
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
fn a_command_click_behind_toggles_its_row_and_focuses_the_list() -> TestResult {
    let mut window = behind(true)?;
    let at = first_press(&mut window, 3, COMMAND)?;
    assert_eq!(rows(&mut window), [0, 1, 3]);
    assert_eq!(window.focus_target(), Some(id(LIST)));
    assert_eq!(window.probe(), Some(ReorderProbe::ARMED));
    window.release(at);
    assert_eq!(window.probe(), None);
    for (index, left) in [(3, vec![0, 1]), (0, vec![1]), (1, vec![])] {
        let at = first_press(&mut window, index, COMMAND)?;
        window.release(at);
        assert_eq!(rows(&mut window), left, "after row {index}");
    }
    Ok(())
}

/// Each press as a key window takes it, whatever keys are held: the selection, the endpoints
/// and the focus are the same.
#[test]
fn a_press_on_a_row_behind_does_what_it_does_in_a_key_window() -> TestResult {
    let held = |platform, shift, alt| Modifiers {
        platform,
        shift,
        alt,
        ..Modifiers::default()
    };
    for modifiers in [
        held(false, false, false),
        held(false, true, false),
        held(false, false, true),
        held(true, false, false),
        held(true, true, false),
        held(true, false, true),
    ] {
        // Selected, not selected, and no row.
        for index in [1, 3, 4] {
            let mut key = behind(true)?;
            key.activate();
            let at = key.list(f32::from(index) * 20.0 + 5.0)?;
            key.press_with(at, 1, modifiers, MouseButton::Left);
            key.release(at);
            let mut window = behind(true)?;
            first_press(&mut window, index, modifiers)?;
            if comes_forward(modifiers) {
                window.activate();
            }
            window.release(at);
            let case = format!("row {index}, {modifiers:?}");
            assert_eq!(selected(&mut window), selected(&mut key), "{case}");
            assert_eq!(endpoints(&mut window), endpoints(&mut key), "{case}");
            assert_eq!(window.focus_target(), key.focus_target(), "{case}");
        }
    }
    Ok(())
}

#[test]
fn a_first_click_with_control_selects_nothing() -> TestResult {
    let mut window = behind(false)?;
    first_press(
        &mut window,
        3,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    )?;
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 2 }]
    );
    Ok(())
}

/// The window is key before the press, but the surface has not heard it: GPUI passes the
/// notice on in a task, and marks no press of a window that is key.
#[test]
fn a_press_that_beats_the_notice_of_the_key_window_selects() -> TestResult {
    let mut window = behind(false)?;
    down(&mut window, 65.0, Modifiers::default(), 1)?;
    assert_eq!(selected(&mut window), only(3));
    Ok(())
}

#[test]
fn a_first_press_drags_its_row() -> TestResult {
    for (modifiers, key_before_move) in [
        (Modifiers::default(), false),
        (Modifiers::default(), true),
        (COMMAND, false),
    ] {
        let mut window = behind(true)?;
        first_press(&mut window, 2, modifiers)?;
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
            "key before the move: {key_before_move}, {modifiers:?}"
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
        if comes_forward(modifiers) {
            window.activate();
        }
        window.release(at);
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 0, count: 2 }]
        );
        assert_eq!(window.focus_target(), focused);
    }
    Ok(())
}
