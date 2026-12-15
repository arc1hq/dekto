//! Decides what a request to quit does while the app may want to ask the person first
//! (QUIT-2). A pure state machine: the caller passes the time in and carries out the
//! [`Effect`] that comes back, so every rule runs in a test without a window, a clock or
//! JS.
//!
//! One gate serves the whole process and sits in front of `application::Exit`, which
//! stays the only way out. Only quits the person asks for go through the gate. Its one
//! promise: whatever the bundle does, a person who keeps asking, with pauses of at
//! least [`QUIT_REPEAT`], is offered "Quit Anyway" (or the app quits) by their
//! [`QUIT_REFUSALS_TOTAL`] + 1st request, and by their [`QUIT_REFUSALS`] + 1st when the
//! refusals fall within [`QUIT_REFUSAL_WINDOW`]. That offer is a native alert that never
//! involves JS.

use dekto_core::QuitRequestId;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How long JS has to take a request before Dekto says the app is not responding.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "ask-3 starts the delivery timer and removes this")
)]
pub(crate) const QUIT_DELIVERY: Duration = Duration::from_secs(2);

/// A request closer than this to the one before it belongs to the same press, so a held
/// Cmd-Q asks once.
pub(crate) const QUIT_REPEAT: Duration = Duration::from_secs(1);

/// This many refusals within [`QUIT_REFUSAL_WINDOW`] make the next request open Dekto's
/// alert.
pub(crate) const QUIT_REFUSALS: usize = 2;

/// The time in which [`QUIT_REFUSALS`] are counted.
pub(crate) const QUIT_REFUSAL_WINDOW: Duration = Duration::from_secs(30);

/// This many refusals make the next request open Dekto's alert however far apart they
/// were. Without it, an app that always refuses would hold a person who asks less often
/// than the window notices.
pub(crate) const QUIT_REFUSALS_TOTAL: usize = 5;

/// What the caller does now. Each call of the gate returns exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "the gate has already moved on and expects the effect to be carried out"]
pub(crate) enum Effect {
    /// Nothing.
    Nothing,
    /// Bring the main window, which shows Dekto's alert, to the front.
    BringForward,
    /// Quit through `Exit::quit`.
    Quit,
    /// Bring the main window to the front, end any native sheet on it, post this request
    /// to JS, and call [`QuitGate::delivery_ended`] with it after [`QUIT_DELIVERY`].
    Ask(QuitRequestId),
    /// Bring the main window to the front, end any native sheet on it and show Dekto's
    /// own alert, then call [`QuitGate::alert_ended`] with `alert` exactly once.
    Alert {
        /// Names this alert. No two alerts of the process share one.
        alert: QuitRequestId,
        /// What the alert says happened.
        reason: AlertReason,
    },
}

/// Why Dekto shows its own alert instead of leaving the question to the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlertReason {
    /// JS did not take the request: "… is not responding."
    NotResponding,
    /// The person asked again while the app was deciding: "… has not finished closing."
    NotFinished,
    /// The app kept refusing: "… asked to stay open."
    AskedToStayOpen,
}

/// How Dekto's alert ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "ask-3 reports the alert's end and removes this")
)]
pub(crate) enum AlertOutcome {
    /// The person chose Quit Anyway.
    QuitAnyway,
    /// The person chose Cancel.
    Cancelled,
    /// The platform could not show the alert.
    NotShown,
    /// The alert ended without a click, because its session was replaced or stopped.
    Ended,
}

/// What taking a request back from JS found. Take and withdraw share one lock, so it is
/// always exactly one of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "ask-3 withdraws requests and removes this")
)]
pub(crate) enum Withdrawal {
    /// JS had not taken the request, and now never will.
    Withdrawn,
    /// JS took the request first and may still answer it.
    Taken,
}

/// Where the one open request is. Each phase names the request it belongs to, so a
/// timer, an answer or an alert outcome that arrives late matches nothing.
#[derive(Debug)]
enum Phase {
    /// No request is open.
    Idle,
    /// Posted to JS and not known to be taken; its [`QUIT_DELIVERY`] is running.
    Asked(QuitRequestId),
    /// JS took the request and the app is deciding, for as long as it likes.
    Deciding(QuitRequestId),
    /// Dekto's own alert is up and only its outcome decides.
    OwnAlert(QuitRequestId),
}

/// The refusals since Dekto last showed its alert, or since the session began.
#[derive(Debug, Default)]
struct Refusals {
    total: usize,
    /// When the newest ones came, oldest first; at most [`QUIT_REFUSALS`].
    recent: VecDeque<Instant>,
}

impl Refusals {
    fn record(&mut self, now: Instant) {
        // Saturating is exact enough: only reaching `QUIT_REFUSALS_TOTAL` matters.
        self.total = self.total.saturating_add(1);
        if self.recent.len() == QUIT_REFUSALS {
            self.recent.pop_front();
        }
        self.recent.push_back(now);
    }

    /// Whether the app has used up its refusals, so Dekto asks the person itself. The
    /// only place that decides it.
    fn spent(&self, now: Instant) -> bool {
        let within_window = self.recent.len() == QUIT_REFUSALS
            && self.recent.front().is_some_and(|&oldest| {
                now.saturating_duration_since(oldest) <= QUIT_REFUSAL_WINDOW
            });
        within_window || self.total >= QUIT_REFUSALS_TOTAL
    }
}

/// The process's quit decision; see the module doc.
#[derive(Debug)]
pub(crate) struct QuitGate {
    /// Whether the running session's app has a handler to ask.
    handler_mounted: bool,
    phase: Phase,
    /// When the person last asked, while that press can still repeat.
    last_press: Option<Instant>,
    refusals: Refusals,
    /// The next unused identity. It outlives sessions, so an answer or an alert outcome
    /// of a replaced session never matches a later request.
    next_id: QuitRequestId,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "ask-3 routes quits through the gate and removes this"
    )
)]
impl QuitGate {
    /// An idle gate with nothing to ask.
    pub(crate) fn new() -> Self {
        Self::starting_at(QuitRequestId::FIRST)
    }

    fn starting_at(next_id: QuitRequestId) -> Self {
        Self {
            handler_mounted: false,
            phase: Phase::Idle,
            last_press: None,
            refusals: Refusals::default(),
            next_id,
        }
    }

    /// Records whether the app has a handler to ask. It decides only what the next
    /// request does: an open request stays open when its handler goes away, because the
    /// app may still be saving.
    pub(crate) fn set_handler_mounted(&mut self, mounted: bool) {
        self.handler_mounted = mounted;
    }

    /// The person asked to quit. `withdraw` takes the named request back from JS; it is
    /// called at most once, and only when JS is not known to have taken the request. It
    /// must not call the gate.
    pub(crate) fn request(
        &mut self,
        now: Instant,
        withdraw: impl FnOnce(QuitRequestId) -> Withdrawal,
    ) -> Effect {
        let previous = self.last_press.replace(now);
        if previous.is_some_and(|previous| now.saturating_duration_since(previous) < QUIT_REPEAT) {
            return Effect::Nothing;
        }
        match self.phase {
            Phase::Idle if !self.handler_mounted => {
                // Nothing was asked, so there is no press to absorb repeats of: every
                // request quits until one does.
                self.last_press = None;
                Effect::Quit
            }
            Phase::Idle if self.refusals.spent(now) => {
                let alert = self.take_id();
                self.open_alert(alert, AlertReason::AskedToStayOpen)
            }
            Phase::Idle => {
                let request = self.take_id();
                self.phase = Phase::Asked(request);
                Effect::Ask(request)
            }
            Phase::Asked(request) => {
                let reason = match withdraw(request) {
                    Withdrawal::Withdrawn => AlertReason::NotResponding,
                    Withdrawal::Taken => AlertReason::NotFinished,
                };
                self.open_alert(request, reason)
            }
            Phase::Deciding(request) => self.open_alert(request, AlertReason::NotFinished),
            Phase::OwnAlert(_) => Effect::BringForward,
        }
    }

    /// [`QUIT_DELIVERY`] passed since [`Effect::Ask`] named `request`. Ignored unless
    /// that request is still waiting for JS to take it. `withdraw` is as in
    /// [`Self::request`].
    pub(crate) fn delivery_ended(
        &mut self,
        request: QuitRequestId,
        withdraw: impl FnOnce(QuitRequestId) -> Withdrawal,
    ) -> Effect {
        match self.phase {
            Phase::Asked(open) if open == request => match withdraw(request) {
                Withdrawal::Withdrawn => self.open_alert(request, AlertReason::NotResponding),
                Withdrawal::Taken => {
                    self.phase = Phase::Deciding(request);
                    Effect::Nothing
                }
            },
            _ => Effect::Nothing,
        }
    }

    /// The app answered `request`: `quit` is its decision, false also when its handler
    /// threw. An answer to any request but the open one is spent and changes nothing.
    pub(crate) fn answered(&mut self, request: QuitRequestId, quit: bool, now: Instant) -> Effect {
        match self.phase {
            // The app may answer before the delivery time ends, so before the gate
            // knows that JS took the request.
            Phase::Asked(open) | Phase::Deciding(open) if open == request => {
                self.phase = Phase::Idle;
                if quit {
                    Effect::Quit
                } else {
                    self.refusals.record(now);
                    Effect::Nothing
                }
            }
            _ => Effect::Nothing,
        }
    }

    /// The alert that [`Effect::Alert`] named `alert` ended. The outcome of any alert but
    /// the one that is up changes nothing.
    pub(crate) fn alert_ended(&mut self, alert: QuitRequestId, outcome: AlertOutcome) -> Effect {
        match self.phase {
            Phase::OwnAlert(open) if open == alert => {
                self.phase = Phase::Idle;
                match outcome {
                    // Without its alert the gate has no other way to let the person out.
                    AlertOutcome::QuitAnyway | AlertOutcome::NotShown => Effect::Quit,
                    AlertOutcome::Cancelled | AlertOutcome::Ended => Effect::Nothing,
                }
            }
            _ => Effect::Nothing,
        }
    }

    /// The session was replaced, stopped or failed: nothing is open and there is nothing
    /// to ask until the next session mounts a handler. Late timers, answers and alert
    /// outcomes of the old session match nothing.
    pub(crate) fn reset(&mut self) {
        *self = Self::starting_at(self.next_id);
    }

    /// Hands the question to Dekto's alert. The app's refusals end here: every outcome
    /// of the alert either quits or starts afresh.
    fn open_alert(&mut self, alert: QuitRequestId, reason: AlertReason) -> Effect {
        self.phase = Phase::OwnAlert(alert);
        self.refusals = Refusals::default();
        Effect::Alert { alert, reason }
    }

    fn take_id(&mut self) -> QuitRequestId {
        let id = self.next_id;
        self.next_id = id.next().unwrap_or_else(|| {
            unreachable!("each request the person makes takes at most one of 2^64 identities")
        });
        id
    }
}
