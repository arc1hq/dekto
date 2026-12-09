//! Open and save panels on the windows a session opens beside its main one (dlg-6): a
//! request for such a window's root is a sheet on that window, its closure by a commit,
//! by the platform or with its session resolves the panel `window_closed` and ends its
//! sheet once, while another window's closure leaves the panel up, and the sheet takes
//! that window's input.
use super::file_dialog::{Results, dialog, file, on_main, open_dialog, save_dialog, taken};
use super::session_support::{Stage, first_batch};
use super::windows::{SECOND, SECOND_BOX, close_second, second_window, spec};
use super::*;
use crate::file_dialog::Outcome;
use dekto_core::HostApiError;
use dekto_core::files::{DialogKind, DialogRequest, DialogResult, FileHandle, Right};
use gpui::AnyWindowHandle;
use std::path::PathBuf;
use std::sync::Arc;

/// A third window's root, opened beside [`SECOND`].
const THIRD: u64 = SECOND + 1;

fn on(root: u64, kind: DialogKind) -> DialogRequest {
    DialogRequest {
        root: id(root),
        kind,
    }
}

/// A stage whose running session mounted its first batch and opened [`SECOND`].
fn beside_main() -> Result<Stage, Box<dyn Error>> {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    stage.commit(second_window());
    Ok(stage)
}

/// The platform window that draws `root`, which the session opened beside its main one.
fn window_of(stage: &mut Stage, root: u64) -> AnyWindowHandle {
    stage.read_with(|surface, cx| {
        let core = surface.core.read(cx);
        core.windows
            .iter()
            .find(|window| window.root == id(root))
            .expect("an open window")
            .window
    })
}

fn sheet_open(stage: &mut Stage) -> bool {
    stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get())
}

#[test]
fn a_panel_for_a_window_beside_the_main_one_is_a_sheet_on_that_window() -> TestResult {
    let mut stage = beside_main()?;
    let second = window_of(&mut stage, SECOND);
    let results = Results::default();
    dialog(&stage, on(SECOND, open_dialog(false, false)), &results);
    stage.park();
    assert_eq!(*stage.shared.panel.windows.borrow(), [second]);
    assert_eq!(
        *stage.shared.panel.shown.borrow(),
        [open_dialog(false, false)]
    );
    assert!(sheet_open(&mut stage));
    assert!(
        stage
            .shared
            .panel
            .answer(0, Outcome::Chosen(vec![file("/notes/a.txt")]))
    );
    stage.park();
    let handle = FileHandle::new(1).unwrap();
    let results = taken(&results);
    let [Ok(DialogResult::Opened(picks))] = results.as_slice() else {
        panic!("the pick is admitted: {results:?}")
    };
    assert_eq!(picks[0].handle, handle);
    // Into the session's one table, which every window of the session shares.
    let grants = stage.read_with(|surface, cx| surface.core.read(cx).dropped_files.clone());
    assert_eq!(
        grants.read().unwrap().resolve_for(handle, Right::Read),
        Ok(PathBuf::from("/notes/a.txt"))
    );
    assert!(!sheet_open(&mut stage));
    Ok(())
}

#[test]
fn a_commit_that_closes_the_panel_s_window_resolves_it_and_ends_its_sheet() -> TestResult {
    let mut stage = beside_main()?;
    let results = Results::default();
    dialog(&stage, on(SECOND, save_dialog()), &results);
    stage.park();
    stage.commit(close_second());
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    assert_eq!(*stage.shared.log.borrow(), ["show panel", "end panel"]);
    assert!(!sheet_open(&mut stage));
    // Its wait was dropped with the request, so the panel's answer finds nobody.
    assert!(!stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.park();
    assert!(taken(&results).is_empty());
    // The controller goes on: the next panel is a sheet on the main window.
    dialog(&stage, on_main(open_dialog(false, false)), &results);
    stage.park();
    let main: AnyWindowHandle = stage.process.window.into();
    assert_eq!(stage.shared.panel.windows.borrow()[1], main);
    assert!(stage.shared.panel.answer(1, Outcome::Cancelled));
    stage.park();
    assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    Ok(())
}

#[test]
fn closing_another_window_leaves_the_panel_up() -> TestResult {
    let mut stage = beside_main()?;
    stage.commit(vec![Op::OpenWindow {
        root: id(THIRD),
        window: spec(),
    }]);
    let results = Results::default();
    dialog(&stage, on(SECOND, save_dialog()), &results);
    stage.park();
    stage.commit(vec![Op::CloseWindow { root: id(THIRD) }]);
    assert!(taken(&results).is_empty());
    assert!(sheet_open(&mut stage));
    assert_eq!(*stage.shared.log.borrow(), ["show panel"]);
    assert!(stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.park();
    assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    Ok(())
}

#[test]
fn a_quit_after_the_panel_s_window_closed_ends_its_sheet_once_then_quits() -> TestResult {
    let mut stage = beside_main()?;
    let second = window_of(&mut stage, SECOND);
    let results = Results::default();
    dialog(&stage, on(SECOND, open_dialog(true, false)), &results);
    stage.park();
    let exit = stage.process.exit.clone();
    stage.cx.cx.update(|cx| {
        second
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        // Before the task that would end the closed window's sheet runs.
        exit.quit(cx);
    });
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    stage.park();
    assert_eq!(
        *stage.shared.log.borrow(),
        ["show panel", "end panel", "quit"]
    );
    assert!(taken(&results).is_empty());
    Ok(())
}

#[test]
fn replacement_resolves_a_panel_beside_the_main_window_and_the_next_session_ends_its_sheet()
-> TestResult {
    let mut stage = beside_main()?;
    let results = Results::default();
    dialog(&stage, on(SECOND, open_dialog(false, false)), &results);
    stage.park();
    stage.replace_now()?;
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    assert_eq!(super::windows::windows(&mut stage.cx.cx), 1);
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["show panel", "end panel"]);
    assert!(!stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.show();
    assert!(!sheet_open(&mut stage));
    assert!(taken(&results).is_empty());
    Ok(())
}

#[test]
fn a_panel_dismisses_the_tooltip_shown_in_its_window() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    native.handle().submit(batch(vec![
        Op::OpenWindow {
            root: id(SECOND),
            window: spec(),
        },
        fixtures::view(
            SECOND_BOX,
            Props {
                style: fixtures::sized(100.0, 40.0).into(),
                accessibility: Some(Box::new(dekto_core::Accessibility {
                    tooltip: dekto_core::AccessibilityText::new("beside".to_owned())?,
                    ..dekto_core::Accessibility::default()
                })),
                ..Props::default()
            },
        ),
        fixtures::append(SECOND, SECOND_BOX),
    ]))?;
    native.apply_next()?;
    native.open_window(id(SECOND))?;
    native.select_window(id(SECOND))?;
    // Tooltips follow the pointer in the key window only.
    native.activate();
    native.move_pointer((10.0, 10.0));
    native.advance_clock(500);
    assert_eq!(
        native.tooltip(),
        Some((id(SECOND_BOX), "beside".to_owned()))
    );
    let results = Results::default();
    let pushed = results.clone();
    native
        .handle()
        .dialog(on(SECOND, save_dialog()), Arc::default(), move |result| {
            pushed.lock().unwrap().push(result);
        });
    native.apply_pending()?;
    // The platform panel answers `unavailable` on GPUI's test window, after the sheet
    // took the window's input.
    assert_eq!(taken(&results), [Err(HostApiError::Unavailable)]);
    assert_eq!(native.tooltip(), None);
    Ok(())
}

#[test]
fn answering_a_panel_draws_its_window_again() -> TestResult {
    let mut stage = beside_main()?;
    let results = Results::default();
    dialog(&stage, on(SECOND, save_dialog()), &results);
    stage.park();
    let frames = |stage: &mut Stage| {
        stage.read_with(|surface, cx| {
            let core = surface.core.read(cx);
            let beside = core.windows.surface(id(SECOND)).expect("an open window");
            beside.read(cx).renderer.frames()
        })
    };
    let shown = frames(&mut stage);
    assert!(stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.park();
    assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    // Its Edit items and Close Window, withdrawn while the sheet was up, are offered again.
    assert!(frames(&mut stage) > shown);
    Ok(())
}

#[test]
fn panel_windows_closed_before_either_sheet_ends_end_both_sheets() -> TestResult {
    let mut stage = beside_main()?;
    stage.commit(vec![Op::OpenWindow {
        root: id(THIRD),
        window: spec(),
    }]);
    let (second, third) = (window_of(&mut stage, SECOND), window_of(&mut stage, THIRD));
    let results = Results::default();
    dialog(&stage, on(SECOND, save_dialog()), &results);
    stage.park();
    let controller = stage.read_with(|surface, cx| {
        surface
            .core
            .read(cx)
            .alerts
            .borrow()
            .clone()
            .expect("a running session")
    });
    let next = super::file_dialog::pending(on(THIRD, save_dialog()), &results);
    let remove = |window: AnyWindowHandle, cx: &mut gpui::App| {
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    };
    // In one turn, before the task that ends the first closed window's sheet runs.
    stage.cx.cx.update(|cx| {
        remove(second, cx);
        controller.open_dialog(next, cx);
        remove(third, cx);
    });
    assert_eq!(
        taken(&results),
        [
            Err(HostApiError::WindowClosed),
            Err(HostApiError::WindowClosed)
        ]
    );
    stage.park();
    assert_eq!(
        *stage.shared.log.borrow(),
        ["show panel", "end panel", "end panel"]
    );
    Ok(())
}

#[test]
fn the_main_window_draws_again_when_the_platform_closes_the_panel_s_window() -> TestResult {
    let mut stage = beside_main()?;
    let second = window_of(&mut stage, SECOND);
    let results = Results::default();
    dialog(&stage, on(SECOND, save_dialog()), &results);
    stage.park();
    let shown = stage.read(|surface| surface.renderer.frames());
    stage.cx.cx.update(|cx| {
        second
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    stage.park();
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    // Its Edit items and Close Window are offered again.
    assert!(stage.read(|surface| surface.renderer.frames()) > shown);
    Ok(())
}

#[test]
fn a_panel_beside_the_main_window_draws_the_main_window_again() -> TestResult {
    let mut stage = beside_main()?;
    let before = stage.read(|surface| surface.renderer.frames());
    let results = Results::default();
    dialog(&stage, on(SECOND, save_dialog()), &results);
    stage.park();
    assert_eq!(stage.shared.panel.shown.borrow().len(), 1);
    // Its Edit items and Close Window are withdrawn while the sheet is up.
    assert!(stage.read(|surface| surface.renderer.frames()) > before);
    Ok(())
}
