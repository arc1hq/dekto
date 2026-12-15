//! A sheet on the hidden main window of a menu-bar-only app (TRAY-1 Stage B): an alert,
//! About or a file panel shows the window and activates the app before it begins, and
//! nothing else does. The quit question's reveal is the quit driver's, in its own tests.
use super::file_dialog::{
    Results, dialog, on_main, open_dialog, pending, save_dialog, stopped_pending, taken,
};
use super::session_states::alert;
use super::session_support::Stage;
use super::windows::{SECOND, second_window};
use super::{TestResult, id};
use crate::app_menu::PlatformEffects;
use crate::file_dialog::{Outcome, Panel, Prepared};
use crate::headless::MainWindowCall::{self, GiveFront, Hide, Show, Unhide};
use crate::prompt::{Controller, Presented};
use dekto_core::HostApiError;
use dekto_core::files::{DialogRequest, DialogResult};
use std::{cell::RefCell, rc::Rc};

/// A menu-bar-only app that ran a while: its main window is hidden and the app behind it
/// is in front.
fn hidden() -> Result<Stage, Box<dyn std::error::Error>> {
    let mut stage = Stage::menu_bar_app()?;
    assert!(!stage.cx.simulate_close());
    stage.park();
    assert_eq!(calls(&stage), [Hide, GiveFront]);
    Ok(stage)
}

/// The calls made since the last time this was asked.
fn calls(stage: &Stage) -> Vec<MainWindowCall> {
    stage.menu.main_window.take()
}

/// What shows the window of [`hidden`].
const REVEALED: [MainWindowCall; 2] = [Unhide, Show];

fn controller(stage: &mut Stage) -> Controller {
    stage.read_with(|surface, cx| {
        let alerts = surface.core.read(cx).alerts.borrow().clone();
        alerts.expect("the session's controller")
    })
}

#[test]
fn an_alert_shows_the_hidden_window_and_activates_the_app_each_time() -> TestResult {
    let mut stage = hidden()?;
    for shown in 1..=2 {
        stage.handle().alert_blocking(alert())?;
        stage.park();
        assert_eq!(calls(&stage), REVEALED);
        assert_eq!(stage.menu.counts().activate, shown);
        assert_eq!(stage.shared.titles.borrow().len(), shown);
        stage.shared.answers.borrow()[shown - 1].try_send(0)?;
        stage.park();
        // Answering it leaves the window to the person.
        assert_eq!(calls(&stage), []);
        assert!(!stage.cx.simulate_close());
        stage.park();
        assert_eq!(calls(&stage), [Hide, GiveFront]);
    }
    Ok(())
}

#[test]
fn a_file_panel_shows_the_hidden_window_and_activates_the_app() -> TestResult {
    for kind in [open_dialog(false, false), save_dialog()] {
        let mut stage = hidden()?;
        let results = Results::default();
        dialog(&stage, on_main(kind), &results);
        stage.park();
        assert_eq!(calls(&stage), REVEALED);
        assert_eq!(stage.menu.counts().activate, 1);
        assert_eq!(*stage.shared.log.borrow(), ["show panel"]);
        assert!(stage.shared.panel.answer(0, Outcome::Cancelled));
        stage.park();
        assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    }
    Ok(())
}

#[test]
fn about_shows_the_hidden_window() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    // Without a menu bar the item is out of reach, but its action can still come.
    stage.commit(second_window());
    assert!(!stage.cx.simulate_close());
    stage.park();
    assert_eq!(calls(&stage), [Hide]);
    let alerts = controller(&mut stage);
    stage.cx.cx.update(|cx| alerts.about("Notes", cx));
    assert_eq!(calls(&stage), [Show]);
    assert_eq!(*stage.shared.titles.borrow(), ["Notes"]);
    Ok(())
}

#[test]
fn a_window_hidden_while_another_app_is_in_front_shows_too() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.menu.in_front.set(false);
    assert!(!stage.cx.simulate_close());
    stage.park();
    assert_eq!(calls(&stage), [Hide]);
    stage.handle().alert_blocking(alert())?;
    stage.park();
    // The app never hid itself, so there is nothing to undo.
    assert_eq!(calls(&stage), [Show]);
    assert_eq!(stage.menu.counts().activate, 1);
    Ok(())
}

/// What its effects had been asked for when each sheet was asked for.
#[derive(Clone)]
struct CallsBefore {
    menu: Rc<crate::app_menu::Recorded>,
    sheets: Rc<RefCell<Vec<Vec<MainWindowCall>>>>,
}

impl CallsBefore {
    fn record(&self) {
        let calls = self.menu.main_window.borrow().clone();
        self.sheets.borrow_mut().push(calls);
    }
}

impl Panel for CallsBefore {
    fn prepare(&self, _: &mut gpui::Window) -> Prepared {
        self.record();
        Prepared {
            begin: Box::new(|_, _| Box::pin(std::future::ready(Outcome::Cancelled))),
            end_sheet: None,
        }
    }
}

#[test]
fn the_window_shows_before_its_sheet_is_asked_for() -> TestResult {
    let before = |stage: &Stage| CallsBefore {
        menu: stage.menu.clone(),
        sheets: Rc::default(),
    };
    let install = |stage: &mut Stage, before: &CallsBefore| {
        let (window, presented) = (stage.process.window, before.clone());
        stage.cx.cx.update(|cx| {
            Controller::install_with(
                cx,
                window,
                id(0),
                Rc::new(move |_, _, _| {
                    presented.record();
                    Presented {
                        answer: Box::pin(std::future::ready(Some(0))),
                        end_sheet: None,
                    }
                }),
                Rc::new(before.clone()),
                Rc::new(|_, _| {}),
            )
        })
    };
    let mut stage = hidden()?;
    let seen = before(&stage);
    let alerts = install(&mut stage, &seen);
    stage.cx.cx.update(|cx| alerts.open(alert(), cx));
    assert_eq!(*seen.sheets.borrow(), [REVEALED]);

    let mut stage = hidden()?;
    let seen = before(&stage);
    let alerts = install(&mut stage, &seen);
    let request = pending(on_main(save_dialog()), &Results::default());
    stage.cx.cx.update(|cx| alerts.open_dialog(request, cx));
    assert_eq!(*seen.sheets.borrow(), [REVEALED]);
    Ok(())
}

#[test]
fn a_refused_request_shows_nothing() -> TestResult {
    let mut stage = hidden()?;
    let alerts = controller(&mut stage);
    let results = Results::default();
    // The bundle stopped, and a root no window draws: both refused before any panel.
    let stopped = stopped_pending(on_main(save_dialog()), &results, true);
    let nowhere = DialogRequest {
        root: id(SECOND),
        kind: save_dialog(),
    };
    let nowhere = pending(nowhere, &results);
    let mut elsewhere = alert();
    elsewhere.root = id(SECOND);
    stage.cx.cx.update(|cx| {
        alerts.open_dialog(stopped, cx);
        alerts.open_dialog(nowhere, cx);
        alerts.open(elsewhere, cx);
    });
    stage.park();
    assert_eq!(
        taken(&results),
        [Err(HostApiError::Stopped), Err(HostApiError::WindowClosed)]
    );
    assert!(stage.shared.titles.borrow().is_empty());
    assert_eq!(calls(&stage), []);
    assert_eq!(stage.menu.counts().activate, 0);
    Ok(())
}

#[test]
fn a_panel_on_another_window_leaves_the_main_one_hidden() -> TestResult {
    let mut stage = hidden()?;
    stage.commit(second_window());
    assert_eq!(calls(&stage), [Unhide]);
    let request = DialogRequest {
        root: id(SECOND),
        kind: save_dialog(),
    };
    dialog(&stage, request, &Results::default());
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["show panel"]);
    assert_eq!(calls(&stage), []);
    assert_eq!(stage.menu.counts().activate, 0);
    Ok(())
}

#[test]
fn a_window_on_screen_behind_another_app_stays_there() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.menu.in_front.set(false);
    stage.handle().alert_blocking(alert())?;
    stage.park();
    assert_eq!(stage.shared.titles.borrow().len(), 1);
    assert_eq!(calls(&stage), []);
    assert_eq!(stage.menu.counts().activate, 0);
    Ok(())
}

#[test]
fn a_windowed_app_s_window_stays_where_the_person_put_it() -> TestResult {
    let mut stage = Stage::open()?;
    // As if it were in the Dock, which takes it off screen too.
    let main = stage.process.window;
    main.update(&mut stage.cx.cx, |_, window, _| {
        stage.menu.hide_main(window);
    })?;
    calls(&stage);
    stage.handle().alert_blocking(alert())?;
    stage.park();
    assert_eq!(stage.shared.titles.borrow().len(), 1);
    assert_eq!(calls(&stage), []);
    assert_eq!(stage.menu.counts().activate, 0);
    Ok(())
}
