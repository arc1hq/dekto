//! Dekto's own alert over an app that does not let go: "Quit Anyway" or Cancel (QUIT-2).
//!
//! JS has no part in it. The quit gate waits for its end, and would swallow every later
//! Quit if one were lost, so the end is owed by a [`Reporter`]: reporting consumes it,
//! and dropping it reports [`AlertOutcome::Ended`]. However the alert goes away, the gate
//! hears of it exactly once.

#[cfg(target_os = "macos")]
pub(crate) mod macos;

use super::{Controller, Focus, Showing, Spec};
use crate::quit_gate::{AlertOutcome, AlertReason};
use dekto_core::QuitRequestId;
use gpui::{App, PromptButton, PromptLevel, Task};

/// One showing of Dekto's alert, from the moment it is asked for until its end is
/// reported. Dropping it ends the wait for its answer and reports
/// [`AlertOutcome::Ended`].
pub(super) struct QuitAlert {
    alert: QuitRequestId,
    reporter: Reporter,
    /// Owns the showing at first and then the wait for the answer; dropping it cancels
    /// either.
    wait: Task<()>,
}

impl QuitAlert {
    /// Whether this is the showing of `alert`.
    pub(super) fn is(&self, alert: QuitRequestId) -> bool {
        self.alert == alert
    }

    /// Makes `wait` the work this alert owns, now that the platform has been asked.
    pub(super) fn await_answer(&mut self, wait: Task<()>) {
        self.wait = wait;
    }
}

/// What one showing of Dekto's alert owes the quit gate: exactly one outcome. It cannot
/// be copied and reporting consumes it, so there is never a second one.
struct Reporter(async_channel::Sender<AlertOutcome>);

impl Reporter {
    /// Owes `report` the outcome of `alert`. `report` runs once, in a main-thread task of
    /// its own, so it may do anything the main thread may, quitting included.
    fn new(
        alert: QuitRequestId,
        report: impl FnOnce(QuitRequestId, AlertOutcome, &mut App) + 'static,
        cx: &App,
    ) -> Self {
        let (sender, outcome) = async_channel::bounded(1);
        cx.spawn(async move |cx| {
            // A reporter dropped unused sent nothing: its alert went away with no click.
            let outcome = outcome.recv().await.unwrap_or(AlertOutcome::Ended);
            cx.update(|cx| report(alert, outcome, cx));
        })
        .detach();
        Self(sender)
    }

    fn report(self, outcome: AlertOutcome) {
        // The slot is empty, as this is its only message, and the task above holds the
        // other end for as long as the app runs.
        let _ = self.0.try_send(outcome);
    }
}

/// What Dekto's alert says. Cancel is the cancel-style button and the one the keyboard
/// focus starts on, so Escape and Space answer it. It comes first, so Return, which the
/// first button would have, is not bound to Quit Anyway.
pub(crate) fn spec(app_name: &str, reason: AlertReason) -> Spec {
    let title = match reason {
        AlertReason::NotResponding => format!("“{app_name}” is not responding."),
        AlertReason::NotFinished => format!("“{app_name}” has not finished closing."),
        AlertReason::AskedToStayOpen => format!("“{app_name}” asked to stay open."),
    };
    Spec {
        level: PromptLevel::Warning,
        title,
        detail: Some("Changes you have not saved may be lost.".to_owned()),
        buttons: vec![
            PromptButton::Cancel("Cancel".into()),
            PromptButton::Other("Quit Anyway".into()),
        ],
        // It can come up while the person types: one space must not end the app.
        focus: Focus::Cancel,
    }
}

/// What the platform's answer to [`spec`]'s buttons means for the gate.
pub(crate) fn outcome(answer: Option<usize>) -> AlertOutcome {
    match answer {
        Some(0) => AlertOutcome::Cancelled,
        Some(1) => AlertOutcome::QuitAnyway,
        // Neither button: something ended the sheet with a code of its own.
        Some(_) => AlertOutcome::Ended,
        // The platform gave up its side without an answer. A sheet that was shown always
        // answers, so this one never was.
        None => AlertOutcome::NotShown,
    }
}

impl Controller {
    /// Shows Dekto's alert `alert` for `reason` as a sheet on the main window, in the
    /// place of whatever is up, which ends as [`Controller::end_sheet_up`] says. While it
    /// is up, or on its way, the app's alerts, its panels and About are refused as behind
    /// any other sheet.
    ///
    /// `report` hears how it ended, with `alert`, exactly once and never before this
    /// returns: [`AlertOutcome::NotShown`] when this controller was already closed, the
    /// window is gone or the platform did not show it, and [`AlertOutcome::Ended`] when the
    /// window closed, the session was replaced, the app quit, [`Controller::end_sheet_up`]
    /// ended it or another of Dekto's alerts took its place.
    ///
    /// The alert is presented from a later main-thread task, so this may be called inside
    /// an update of the window, as from its close button.
    pub(crate) fn show_quit_alert(
        &self,
        alert: QuitRequestId,
        reason: AlertReason,
        app_name: &str,
        report: impl FnOnce(QuitRequestId, AlertOutcome, &mut App) + 'static,
        cx: &App,
    ) {
        let reporter = Reporter::new(alert, report, cx);
        if self.closed() {
            reporter.report(AlertOutcome::NotShown);
            return;
        }
        let controller = self.clone();
        let spec = spec(app_name, reason);
        let showing = cx.spawn(async move |cx| {
            // `end_sheet` ends whatever sheet is attached when it runs, so every sheet
            // left to end goes before this one begins.
            let sheets = std::mem::take(&mut controller.state.borrow_mut().inherited);
            for end_sheet in sheets {
                end_sheet();
            }
            // Ending a sheet calls back into the app, which may have ended this alert. Its
            // task is cancelled then, but runs on to its next wait.
            if controller.shows(alert) {
                cx.update(|cx| controller.present(Showing::Quit(alert), spec, cx));
            }
        });
        let next = QuitAlert {
            alert,
            reporter,
            wait: showing,
        };
        self.replace_sheet_up(Some(next), cx);
    }

    /// Ends Dekto's alert, if one is up or on its way, as [`Controller::end_sheet_up`]
    /// says, and leaves every other sheet alone.
    pub(crate) fn end_quit_alert(&self, cx: &App) {
        let up = self.state.borrow().quit_alert.is_some();
        if up {
            self.end_sheet_up(cx);
        }
    }

    /// Whether `alert` is the alert of Dekto's that is up or on its way.
    fn shows(&self, alert: QuitRequestId) -> bool {
        self.state
            .borrow()
            .quit_alert
            .as_ref()
            .is_some_and(|up| up.is(alert))
    }

    /// Reports `outcome` as the end of `alert`, if that alert is still up. Once it is not,
    /// its end has been reported.
    pub(super) fn finish_quit_alert(&self, alert: QuitRequestId, outcome: AlertOutcome) {
        let ended = self
            .state
            .borrow_mut()
            .quit_alert
            .take_if(|up| up.is(alert));
        if let Some(QuitAlert { reporter, wait, .. }) = ended {
            self.sheet_open.set(false);
            reporter.report(outcome);
            // When this runs inside the wait itself, GPUI drops it after the current poll.
            drop(wait);
        }
    }
}
