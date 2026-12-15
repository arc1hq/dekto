//! Dekto's own alert (QUIT-2): it takes the place of whatever sheet is up, and however it
//! ends the quit gate hears of it exactly once. The tables run every way it can end over
//! every sheet that can be up before it, through the production process wiring.

use super::alert::{
    DuringEnd, WINDOW_CLOSED, answer, controlled, open, request, seam, second, sheet_seam,
};
use super::file_dialog::{Results, dialog, on_main, open_dialog, save_dialog, taken};
use super::session_states::alert;
use super::session_support::{Stage, first_batch};
use super::windows::{SECOND, second_window};
use super::*;
use crate::file_dialog::Outcome;
use crate::prompt::{Answer, Controller, Focus, Presented, Presenter, PromptButton, Spec};
use crate::quit_gate::{AlertOutcome, AlertReason, Effect, QUIT_REPEAT, QuitGate, Withdrawal};
use dekto_core::files::{DialogRequest, DialogResult};
use dekto_core::{AlertRequestId, AlertResult, AlertServiceError, HostApiError, QuitRequestId};
use gpui::{App, PromptLevel};
use std::time::Instant;

type Reports = Rc<RefCell<Vec<(QuitRequestId, AlertOutcome)>>>;

/// A reporter that records what it is told.
fn recording(
    reports: &Reports,
) -> impl FnOnce(QuitRequestId, AlertOutcome, &mut App) + use<> + 'static {
    let reports = reports.clone();
    move |alert, outcome, _| reports.borrow_mut().push((alert, outcome))
}

/// Asks `controller` for the first alert of the process, unsettled.
fn show(cx: &mut TestAppContext, controller: &Controller, reports: &Reports) {
    cx.update(|cx| {
        controller.show_quit_alert(
            QuitRequestId::FIRST,
            AlertReason::NotFinished,
            "Notes",
            recording(reports),
            cx,
        );
    });
}

/// What is up when Dekto's alert is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Before {
    Nothing,
    Alert,
    Panel,
    /// A panel on a window the session opened beside its main one.
    PanelBeside,
    About,
    /// About, with an alert of the app waiting behind it.
    AboutAndAlert,
}

impl Before {
    const ALL: [Self; 6] = [
        Self::Nothing,
        Self::Alert,
        Self::Panel,
        Self::PanelBeside,
        Self::About,
        Self::AboutAndAlert,
    ];

    /// What ending this sheet, and showing it if it is a panel, leaves in the log.
    fn log(self) -> &'static [&'static str] {
        match self {
            Self::Nothing => &[],
            Self::Alert | Self::About | Self::AboutAndAlert => &["end sheet"],
            Self::Panel | Self::PanelBeside => &["show panel", "end panel"],
        }
    }
}

/// A running session with `before` up, and the gate that asks for Dekto's alert over it.
struct Scene {
    stage: Stage,
    before: Before,
    controller: Controller,
    panels: Results,
    gate: QuitGate,
    now: Instant,
    /// The latest alert the gate asked for.
    asked: Option<QuitRequestId>,
    reports: Reports,
    /// Prompts presented before Dekto's alert was asked for.
    prompts: usize,
}

impl Scene {
    fn with(before: Before) -> Result<Self, Box<dyn Error>> {
        let mut stage = Stage::open()?;
        stage.commit(first_batch().ops);
        stage.commit(second_window());
        let panels = Results::default();
        match before {
            Before::Nothing => {}
            Before::Alert => stage.handle().alert_blocking(alert())?,
            Before::Panel => dialog(&stage, on_main(open_dialog(false, false)), &panels),
            Before::PanelBeside => dialog(
                &stage,
                DialogRequest {
                    root: id(SECOND),
                    kind: save_dialog(),
                },
                &panels,
            ),
            Before::About | Before::AboutAndAlert => {
                stage.cx.dispatch_action(crate::app_menu::About);
            }
        }
        stage.park();
        if before == Before::AboutAndAlert {
            stage.handle().alert_blocking(alert())?;
            stage.park();
        }
        let controller = stage.read_with(|surface, cx| {
            let alerts = &surface.core.read(cx).alerts;
            alerts.borrow().clone().expect("a running session")
        });
        let prompts = stage.shared.answers.borrow().len();
        let mut scene = Self {
            stage,
            before,
            controller,
            panels,
            gate: QuitGate::new(),
            now: Instant::now(),
            asked: None,
            reports: Reports::default(),
            prompts,
        };
        assert_eq!(scene.sheet_open(), before != Before::Nothing, "{before:?}");
        assert!(scene.app_results().is_empty(), "{before:?}");
        scene.gate.set_handler_mounted(true);
        Ok(scene)
    }

    fn sheet_open(&mut self) -> bool {
        self.stage
            .read_with(|surface, cx| surface.core.read(cx).sheet_open.get())
    }

    /// The person asks to quit; the app took every earlier request.
    fn press(&mut self) -> Effect {
        self.now += QUIT_REPEAT;
        self.gate.request(self.now, |_| Withdrawal::Taken)
    }

    /// The person asks twice, so the gate asks for Dekto's alert, unsettled.
    fn ask(&mut self) {
        assert!(matches!(self.press(), Effect::Ask(_)));
        let Effect::Alert { alert, reason } = self.press() else {
            panic!("asking again opens Dekto's alert")
        };
        self.asked = Some(alert);
        let report = recording(&self.reports);
        self.stage.cx.cx.update(|cx| {
            self.controller
                .show_quit_alert(alert, reason, "Notes", report, cx);
        });
    }

    /// Asks for Dekto's alert and settles, which presents it.
    fn show(&mut self) {
        self.ask();
        self.stage.park();
        assert!(self.shown(), "{:?}", self.before);
    }

    /// Whether Dekto's alert reached the platform.
    fn shown(&self) -> bool {
        let presented = self.stage.shared.answers.borrow().len() - self.prompts;
        assert!(presented <= 1);
        presented == 1
    }

    /// The platform answers Dekto's alert; false when nobody waits for it any more.
    fn answer(&self, index: usize) -> bool {
        self.stage
            .shared
            .answers
            .borrow()
            .get(self.prompts)
            .is_some_and(|answer| answer.try_send(index).is_ok())
    }

    fn end_sheet_up(&mut self) {
        self.stage
            .cx
            .cx
            .update(|cx| self.controller.end_sheet_up(cx));
    }

    fn quit(&mut self) {
        let exit = self.stage.process.exit.clone();
        self.stage.cx.cx.update(|cx| exit.quit(cx));
    }

    /// The results the app's own alert and panel requests got so far.
    fn app_results(&self) -> Vec<String> {
        let mut results = self.stage.calls_of(1);
        results.retain(|call| call.starts_with("alert "));
        let panels = self.panels.lock().unwrap();
        results.extend(panels.iter().map(|result| format!("panel {result:?}")));
        results
    }

    /// The one result a request of the app that was up gets when its sheet is ended.
    fn app_closed(&self) -> Vec<String> {
        match self.before {
            Before::Nothing | Before::About => vec![],
            Before::Alert | Before::AboutAndAlert => {
                vec![format!("alert {:?} {WINDOW_CLOSED:?}", alert().id)]
            }
            Before::Panel | Before::PanelBeside => {
                let closed: Result<DialogResult, _> = Err(HostApiError::WindowClosed);
                vec![format!("panel {closed:?}")]
            }
        }
    }

    /// Dekto's alert reported `expected` and nothing else, nothing that happens later
    /// reports again, and the gate it answers to does not swallow the next request.
    fn assert_reported_once(&mut self, expected: AlertOutcome, how: &str) {
        let case = format!("{how} over {:?}", self.before);
        let reported = self.reports.borrow().clone();
        let [(alert, outcome)] = reported.as_slice() else {
            panic!("{case}: {reported:?}")
        };
        assert_eq!(*outcome, expected, "{case}");
        self.answer(0);
        self.answer(1);
        self.stage.park();
        self.end_sheet_up();
        self.quit();
        self.stage.park();
        self.stage.shared.answers.borrow_mut().clear();
        self.stage.park();
        assert_eq!(*self.reports.borrow(), reported, "{case}");
        let quits = matches!(expected, AlertOutcome::QuitAnyway | AlertOutcome::NotShown);
        let effect = self.gate.alert_ended(*alert, *outcome);
        assert_eq!(effect == Effect::Quit, quits, "{case}");
        assert!(matches!(self.press(), Effect::Ask(_)), "{case}");
    }
}

/// One way Dekto's alert ends, and what it reports.
struct End {
    how: &'static str,
    act: fn(&mut Scene),
    outcome: AlertOutcome,
}

/// What ends the alert whether it is shown already or still on its way.
const FROM_OUTSIDE: [End; 5] = [
    End {
        how: "the window closed",
        act: |scene| scene.stage.close_window(),
        outcome: AlertOutcome::Ended,
    },
    End {
        how: "the session was replaced",
        act: |scene| {
            scene.stage.replace_now().expect("a live window");
        },
        outcome: AlertOutcome::Ended,
    },
    End {
        how: "the app quit",
        act: Scene::quit,
        outcome: AlertOutcome::Ended,
    },
    End {
        how: "the session stopped",
        act: Scene::end_sheet_up,
        outcome: AlertOutcome::Ended,
    },
    End {
        how: "the app quit and then its window closed",
        act: |scene| {
            scene.quit();
            scene.stage.close_window();
        },
        outcome: AlertOutcome::Ended,
    },
];

/// How the platform answers the alert once it is shown.
const ANSWERS: [End; 4] = [
    End {
        how: "Cancel",
        act: |scene| assert!(scene.answer(0)),
        outcome: AlertOutcome::Cancelled,
    },
    End {
        how: "Quit Anyway",
        act: |scene| assert!(scene.answer(1)),
        outcome: AlertOutcome::QuitAnyway,
    },
    End {
        how: "a code of neither button",
        act: |scene| assert!(scene.answer(2)),
        outcome: AlertOutcome::Ended,
    },
    End {
        how: "the platform gave up without an answer",
        act: |scene| {
            scene.stage.shared.answers.borrow_mut().pop();
        },
        outcome: AlertOutcome::NotShown,
    },
];

/// Another of Dekto's alerts takes the place of the one that is shown.
const REPLACED: End = End {
    how: "another of Dekto's alerts took its place",
    act: |scene| {
        let alert = scene.asked.expect("an alert that is up");
        let next = alert.next().expect("an identity left");
        scene.stage.cx.cx.update(|cx| {
            let reason = AlertReason::AskedToStayOpen;
            scene
                .controller
                .show_quit_alert(next, reason, "Notes", |_, _, _| {}, cx);
        });
    },
    outcome: AlertOutcome::Ended,
};

#[test]
fn every_end_of_the_shown_alert_is_reported_once_over_every_sheet() -> TestResult {
    for before in Before::ALL {
        for End { how, act, outcome } in ANSWERS.iter().chain(&FROM_OUTSIDE).chain([&REPLACED]) {
            let mut scene = Scene::with(before)?;
            scene.show();
            assert!(scene.reports.borrow().is_empty(), "{how} over {before:?}");
            act(&mut scene);
            scene.stage.park();
            scene.assert_reported_once(*outcome, how);
            assert_eq!(
                scene.app_results(),
                scene.app_closed(),
                "{how} over {before:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_alert_ended_on_its_way_is_never_shown_and_is_reported_once() -> TestResult {
    for before in Before::ALL {
        for End { how, act, outcome } in &FROM_OUTSIDE {
            let mut scene = Scene::with(before)?;
            scene.ask();
            act(&mut scene);
            scene.stage.park();
            assert!(!scene.shown(), "{how} over {before:?}");
            scene.assert_reported_once(*outcome, how);
            // The sheet that was up ended all the same, once, and a quit came after it.
            let mut log = scene.stage.shared.log.borrow().clone();
            assert_eq!(log.last(), Some(&"quit"), "{how} over {before:?}");
            log.retain(|entry| *entry != "quit");
            assert_eq!(log, before.log(), "{how} over {before:?}");
            assert_eq!(scene.app_results(), scene.app_closed());
        }
    }
    Ok(())
}

#[test]
fn an_alert_asked_of_a_closed_controller_is_reported_not_shown() -> TestResult {
    for End { how, act, .. } in &FROM_OUTSIDE[..3] {
        for before in Before::ALL {
            let mut scene = Scene::with(before)?;
            act(&mut scene);
            scene.stage.park();
            scene.ask();
            // Never from inside the call.
            assert!(scene.reports.borrow().is_empty());
            scene.stage.park();
            assert!(!scene.shown(), "{how} over {before:?}");
            scene.assert_reported_once(AlertOutcome::NotShown, how);
        }
    }
    Ok(())
}

#[test]
fn a_window_that_cannot_show_the_alert_is_reported_not_shown() -> TestResult {
    struct Other;
    impl gpui::Render for Other {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::Empty
        }
    }
    for before in Before::ALL {
        let mut scene = Scene::with(before)?;
        scene.ask();
        // The window is open, but the surface the alert belongs to is not in it any more.
        scene.stage.cx.update(|window, cx| {
            window.replace_root(cx, |_, _| Other);
        });
        scene.stage.park();
        assert!(!scene.shown(), "{before:?}");
        assert_eq!(scene.app_results(), scene.app_closed(), "{before:?}");
        scene.assert_reported_once(AlertOutcome::NotShown, "the window cannot show it");
    }
    Ok(())
}

#[gpui::test]
fn a_second_alert_of_dektos_takes_the_place_of_the_first(cx: &mut TestAppContext) {
    let (presenter, specs, answers) = seam();
    let (_, controller, _) = controlled(cx, presenter);
    let reports = Reports::default();
    show(cx, &controller, &reports);
    cx.run_until_parked();
    let next = QuitRequestId::FIRST.next().unwrap();
    cx.update(|cx| {
        controller.show_quit_alert(
            next,
            AlertReason::AskedToStayOpen,
            "Notes",
            recording(&reports),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(specs.borrow().len(), 2);
    let first = (QuitRequestId::FIRST, AlertOutcome::Ended);
    assert_eq!(*reports.borrow(), [first]);
    // The first one's answer finds nobody; the second one's is its own.
    assert!(!answer(&answers, 0, 1));
    assert!(answer(&answers, 1, 0));
    cx.run_until_parked();
    assert_eq!(*reports.borrow(), [first, (next, AlertOutcome::Cancelled)]);
}

#[gpui::test]
fn the_alert_names_the_app_and_the_reason_and_escape_answers_cancel(cx: &mut TestAppContext) {
    let (presenter, specs, answers) = seam();
    let (_, controller, _) = controlled(cx, presenter);
    let mut alert = QuitRequestId::FIRST;
    for (reason, title) in [
        (AlertReason::NotResponding, "“Notes” is not responding."),
        (
            AlertReason::NotFinished,
            "“Notes” has not finished closing.",
        ),
        (AlertReason::AskedToStayOpen, "“Notes” asked to stay open."),
    ] {
        specs.borrow_mut().clear();
        let reports = Reports::default();
        cx.update(|cx| {
            controller.show_quit_alert(alert, reason, "Notes", recording(&reports), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            *specs.borrow(),
            [Spec {
                level: PromptLevel::Warning,
                title: title.into(),
                detail: Some("Changes you have not saved may be lost.".into()),
                buttons: vec![
                    PromptButton::Cancel("Cancel".into()),
                    PromptButton::Other("Quit Anyway".into()),
                ],
                // Space presses the focused button.
                focus: Focus::Cancel,
            }]
        );
        // The platform answers Escape with the cancel-style button's index.
        let escape = specs.borrow()[0]
            .buttons
            .iter()
            .position(PromptButton::is_cancel)
            .unwrap();
        let shown = answers.borrow().len() - 1;
        assert!(answer(&answers, shown, escape));
        cx.run_until_parked();
        assert_eq!(*reports.borrow(), [(alert, AlertOutcome::Cancelled)]);
        alert = alert.next().unwrap();
    }
}

/// A presenter that begins its sheet when the answer is first polled, as Dekto's own
/// `NSAlert` does, and logs it. `present` runs inside the presenter.
fn begins_when_polled(
    cx: &TestAppContext,
    log: &Log,
    present: impl Fn(&mut gpui::Window) + 'static,
) -> Presenter {
    let (app, log) = (cx.clone(), log.clone());
    Rc::new(move |_, window, _| {
        present(window);
        let (app, log) = (app.clone(), log.clone());
        let answer: Answer = Box::pin(async move {
            // `AppKit` may call back into the app from inside `beginSheetModalForWindow:`,
            // so this must be outside every update; inside one it would panic.
            app.update(|_| log.borrow_mut().push("begin sheet"));
            Some(0)
        });
        Presented {
            answer,
            end_sheet: None,
        }
    })
}

#[gpui::test]
fn a_sheet_begun_by_its_answer_begins_outside_every_update(cx: &mut TestAppContext) {
    let log = Log::default();
    let presenter = begins_when_polled(cx, &log, |_| {});
    let (_, controller, _) = controlled(cx, presenter);
    let reports = Reports::default();
    show(cx, &controller, &reports);
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["begin sheet"]);
    assert_eq!(
        *reports.borrow(),
        [(QuitRequestId::FIRST, AlertOutcome::Cancelled)]
    );
}

#[gpui::test]
fn a_sheet_never_begins_on_a_window_that_closed_after_it_was_presented(cx: &mut TestAppContext) {
    let log = Log::default();
    let presenter = begins_when_polled(cx, &log, gpui::Window::remove_window);
    let (_, controller, _) = controlled(cx, presenter);
    let reports = Reports::default();
    show(cx, &controller, &reports);
    cx.run_until_parked();
    assert_eq!(controller.invocations.get(), 1);
    assert!(log.borrow().is_empty());
    assert_eq!(
        *reports.borrow(),
        [(QuitRequestId::FIRST, AlertOutcome::Ended)]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_response_code_names_a_button_or_means_ended() {
    use crate::prompt::{alert::macos::answered, quit_alert::outcome};
    use objc2_app_kit::{
        NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertThirdButtonReturn,
        NSModalResponse, NSModalResponseAbort, NSModalResponseCancel, NSModalResponseContinue,
        NSModalResponseOK, NSModalResponseStop,
    };
    let reported = |response| outcome(Some(answered(response)));
    assert_eq!(reported(NSAlertFirstButtonReturn), AlertOutcome::Cancelled);
    assert_eq!(
        reported(NSAlertSecondButtonReturn),
        AlertOutcome::QuitAnyway
    );
    for code in [
        NSAlertFirstButtonReturn - 1,
        NSAlertThirdButtonReturn,
        NSModalResponseStop,
        NSModalResponseAbort,
        NSModalResponseContinue,
        NSModalResponseCancel,
        NSModalResponseOK,
        // What the controller ends a sheet with.
        NSModalResponse::MAX,
        NSModalResponse::MIN,
    ] {
        assert_eq!(reported(code), AlertOutcome::Ended, "{code}");
    }
}

/// GPUI's test window has no `AppKit` view, so the alert goes through GPUI's prompt here,
/// as it does off macOS.
#[gpui::test]
fn the_platform_prompt_shows_the_alert_and_answers_quit_anyway(cx: &mut TestAppContext) {
    let (_, controller, _) = controlled(cx, crate::prompt::native());
    let reports = Reports::default();
    show(cx, &controller, &reports);
    // Presented from a task, so the caller may be inside an update of the window.
    assert!(!cx.has_pending_prompt());
    cx.run_until_parked();
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "“Notes” has not finished closing.".into(),
            "Changes you have not saved may be lost.".into()
        ))
    );
    cx.simulate_prompt_answer("Quit Anyway");
    cx.run_until_parked();
    assert_eq!(
        *reports.borrow(),
        [(QuitRequestId::FIRST, AlertOutcome::QuitAnyway)]
    );
}

#[test]
fn the_alert_may_be_asked_for_inside_an_update_of_its_window() -> TestResult {
    let mut scene = Scene::with(Before::Alert)?;
    let (controller, report) = (scene.controller.clone(), recording(&scene.reports));
    // As the window's close button does.
    scene.stage.update(|_, _, cx| {
        controller.show_quit_alert(
            QuitRequestId::FIRST,
            AlertReason::NotFinished,
            "Notes",
            report,
            cx,
        );
    });
    scene.stage.park();
    assert!(scene.shown());
    assert!(scene.answer(0));
    scene.stage.park();
    assert_eq!(
        *scene.reports.borrow(),
        [(QuitRequestId::FIRST, AlertOutcome::Cancelled)]
    );
    Ok(())
}

#[gpui::test]
fn the_report_may_quit_the_app(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (presenter, _, answers) = sheet_seam(&log, &DuringEnd::default());
    let (_, controller, _) = controlled(cx, presenter);
    exit.attach(controller.clone());
    let reports = Reports::default();
    let recorded = reports.clone();
    cx.update(|cx| {
        controller.show_quit_alert(
            QuitRequestId::FIRST,
            AlertReason::NotResponding,
            "Notes",
            move |alert, outcome, cx| {
                recorded.borrow_mut().push((alert, outcome));
                exit.quit(cx);
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!(answer(&answers, 0, 1));
    cx.run_until_parked();
    assert_eq!(
        *reports.borrow(),
        [(QuitRequestId::FIRST, AlertOutcome::QuitAnyway)]
    );
    // The platform ended the sheet it answered for, so only the quit is left.
    assert_eq!(*log.borrow(), ["quit"]);
}

#[gpui::test]
fn the_app_s_sheet_ends_before_dektos_alert_begins(cx: &mut TestAppContext) {
    let (log, during) = (Log::default(), DuringEnd::default());
    let (presenter, specs, _) = sheet_seam(&log, &during);
    let (_, controller, completions) = controlled(cx, presenter);
    open(cx, &controller, request(AlertRequestId::FIRST));
    let shown = specs.clone();
    let presented_first: Rc<RefCell<Option<usize>>> = Rc::default();
    let seen = presented_first.clone();
    *during.borrow_mut() = Some(Box::new(move || {
        *seen.borrow_mut() = Some(shown.borrow().len());
    }));
    show(cx, &controller, &Reports::default());
    // The app hears at once, before anything native happens.
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
    assert!(log.borrow().is_empty());
    cx.run_until_parked();
    // Only the app's own alert had been presented when its sheet ended: ending one later
    // would end Dekto's.
    assert_eq!(*presented_first.borrow(), Some(1));
    assert_eq!(specs.borrow().len(), 2);
    assert_eq!(*log.borrow(), ["end sheet"]);
}

#[gpui::test]
fn a_quit_while_the_app_s_sheet_ends_shows_no_alert(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let during = DuringEnd::default();
    let (presenter, specs, _) = sheet_seam(&log, &during);
    let (_, controller, _) = controlled(cx, presenter);
    exit.attach(controller.clone());
    open(cx, &controller, request(AlertRequestId::FIRST));
    let app = cx.clone();
    // `AppKit` may call back into the app from inside `endSheet:returnCode:`.
    *during.borrow_mut() = Some(Box::new(move || app.clone().update(|cx| exit.quit(cx))));
    let reports = Reports::default();
    show(cx, &controller, &reports);
    cx.run_until_parked();
    assert_eq!(specs.borrow().len(), 1);
    assert_eq!(
        *reports.borrow(),
        [(QuitRequestId::FIRST, AlertOutcome::Ended)]
    );
}

#[test]
fn the_app_s_sheets_are_refused_while_dektos_alert_is_up_and_shown_after_it() -> TestResult {
    let mut scene = Scene::with(Before::Nothing)?;
    let refused = |scene: &mut Scene| -> TestResult {
        scene.stage.handle().alert_blocking(alert())?;
        dialog(
            &scene.stage,
            on_main(open_dialog(false, false)),
            &scene.panels,
        );
        scene
            .stage
            .cx
            .cx
            .update(|cx| scene.controller.about("Notes", cx));
        Ok(())
    };
    // On its way, and up.
    scene.ask();
    refused(&mut scene)?;
    scene.stage.park();
    assert!(scene.shown());
    refused(&mut scene)?;
    scene.stage.park();
    assert!(scene.shown());
    assert!(scene.sheet_open());
    assert!(scene.stage.shared.panel.shown.borrow().is_empty());
    let submission: Result<AlertResult, _> = Err(AlertServiceError::Submission);
    let submission = format!("alert {:?} {submission:?}", alert().id);
    let mut alerts = scene.stage.calls_of(1);
    alerts.retain(|call| call.starts_with("alert "));
    assert_eq!(alerts, [submission.clone(), submission]);
    assert_eq!(
        taken(&scene.panels),
        [Err(HostApiError::Busy), Err(HostApiError::Busy)]
    );
    assert!(scene.answer(0));
    scene.stage.park();
    assert!(!scene.sheet_open());
    dialog(
        &scene.stage,
        on_main(open_dialog(false, false)),
        &scene.panels,
    );
    scene.stage.park();
    assert!(scene.stage.shared.panel.answer(0, Outcome::Cancelled));
    scene.stage.park();
    assert_eq!(taken(&scene.panels), [Ok(DialogResult::Cancelled)]);
    Ok(())
}

#[test]
fn ending_the_sheet_that_is_up_settles_the_app_and_leaves_its_controller_open() -> TestResult {
    for before in Before::ALL {
        let mut scene = Scene::with(before)?;
        scene.end_sheet_up();
        // The app hears before this returns, so a question to it comes after.
        assert_eq!(scene.app_results(), scene.app_closed(), "{before:?}");
        assert!(!scene.sheet_open(), "{before:?}");
        // At once, as an app that is asked to quit does: its sheet begins after the old
        // one ended.
        let alerts = scene.app_results().len();
        scene.stage.handle().alert_blocking(alert())?;
        scene.stage.park();
        assert_eq!(*scene.stage.shared.log.borrow(), before.log(), "{before:?}");
        assert!(scene.shown(), "{before:?}");
        // A late answer of the ended sheet finds nobody.
        if scene.prompts > 0 {
            let late = scene.stage.shared.answers.borrow()[0].try_send(0);
            assert!(late.is_err(), "{before:?}");
        }
        assert!(!scene.stage.shared.panel.answer(0, Outcome::Cancelled));
        assert!(scene.answer(0));
        scene.stage.park();
        assert_eq!(scene.app_results().len(), alerts + 1, "{before:?}");
        assert!(!scene.sheet_open(), "{before:?}");
    }
    Ok(())
}

#[test]
fn ending_a_sheet_inside_a_window_update_offers_the_menu_items_again() -> TestResult {
    use crate::app_menu::CloseWindow;
    for before in [Before::Alert, Before::PanelBeside] {
        let mut scene = Scene::with(before)?;
        let available = |stage: &mut Stage| {
            stage
                .cx
                .cx
                .update(|cx| cx.is_action_available(&CloseWindow))
        };
        let beside = |stage: &mut Stage| {
            stage.read_with(|surface, cx| {
                let core = surface.core.read(cx);
                let beside = core.windows.surface(id(SECOND)).expect("an open window");
                beside.read(cx).renderer.frames()
            })
        };
        let drawn = beside(&mut scene.stage);
        assert!(!available(&mut scene.stage), "{before:?}");
        let controller = scene.controller.clone();
        scene.stage.update(|_, _, cx| controller.end_sheet_up(cx));
        scene.stage.park();
        assert!(available(&mut scene.stage), "{before:?}");
        assert_eq!(
            beside(&mut scene.stage) > drawn,
            before == Before::PanelBeside,
            "{before:?}"
        );
    }
    Ok(())
}

#[gpui::test]
fn ending_a_sheet_with_none_up_does_nothing(cx: &mut TestAppContext) {
    let log = Log::default();
    let (presenter, specs, answers) = sheet_seam(&log, &DuringEnd::default());
    let (_, controller, completions) = controlled(cx, presenter);
    cx.update(|cx| controller.end_sheet_up(cx));
    open(cx, &controller, request(second()));
    assert!(answer(&answers, 0, 0));
    cx.run_until_parked();
    cx.update(|cx| controller.end_sheet_up(cx));
    cx.run_until_parked();
    assert_eq!(specs.borrow().len(), 1);
    assert!(log.borrow().is_empty());
    assert_eq!(
        *completions.borrow(),
        [(second(), Ok(AlertResult::Button { index: 0 }))]
    );
}
