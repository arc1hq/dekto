//! Carries out what the quit gate decides (QUIT-2): every quit the person asks for goes
//! through the process's one [`QuitDriver`], the only caller of [`QuitGate`].
//!
//! While nothing is asked and the running session's app has no handler, a request quits in
//! the same call, as if there were no gate. Otherwise the gate decides in a main-thread task
//! of its own: the request may come from inside an update of the main window (its close
//! button, a menu item), and bringing that window forward or showing a sheet on it needs an
//! update of its own.
//!
//! Nothing here waits on JS. What the app says comes through its session's lane
//! ([`crate::quit_lane`]), which the driver drops when the session is replaced, stops or
//! fails. A question, an answer, a timer or an alert of that session then finds no session,
//! or a gate that knows its identity no more.
//!
//! The platform's own requests have a sender that waits for the decision
//! ([`crate::quit_replies`]). It hears "quits" from [`Exit`], and "stays open" from the
//! driver as soon as the gate has no open question left, however that came about.

#[cfg(any(target_os = "macos", test))]
use crate::quit_replies::Waiting;
use crate::{
    application::Exit,
    prompt::Controller,
    quit_gate::{AlertOutcome, Effect, QUIT_DELIVERY, QuitGate, Withdrawal},
    quit_lane::{Answer, NativeEnd, QuitQuestions},
};
use dekto_core::QuitRequestId;
use gpui::{AnyWindowHandle, App, Task};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Instant,
};

/// The process's quit driver. Cloning shares it.
#[derive(Clone)]
pub(crate) struct QuitDriver(Rc<Driver>);

struct Driver {
    exit: Exit,
    /// The name Dekto's alert calls the app by.
    app_name: String,
    state: RefCell<State>,
    /// Whether a request of the person's has quit the app.
    quitting: Cell<bool>,
}

struct State {
    gate: QuitGate,
    /// The session that can be asked. Without one the gate is idle: whatever ends a session
    /// resets it.
    session: Option<Rc<RunningSession>>,
    /// The end of the open request's delivery time. Dropping it cancels it.
    delivery: Option<Task<()>>,
}

/// What the driver needs of the running session.
struct RunningSession {
    /// The main window, which the app's question and Dekto's alert show on.
    main: AnyWindowHandle,
    alerts: Controller,
    questions: QuitQuestions,
    lane: NativeEnd,
    /// Hands the app's answers to the gate; dropping it stops that.
    _answers: Task<()>,
}

impl RunningSession {
    fn take_back(&self, request: QuitRequestId) -> Withdrawal {
        if (self.questions.take_back)(request) {
            Withdrawal::Withdrawn
        } else {
            Withdrawal::Taken
        }
    }
}

/// What a request does at once.
enum AtOnce {
    Quit,
    /// It repeats the press before it.
    Nothing,
    /// Nothing: the gate has to decide it, in a task.
    Undecided,
}

impl QuitDriver {
    /// A driver that quits through `exit`, at every request until a session starts.
    /// `app_name` is what Dekto's alert calls the app.
    pub(crate) fn new(exit: Exit, app_name: &str) -> Self {
        Self(Rc::new(Driver {
            exit,
            app_name: app_name.to_owned(),
            state: RefCell::new(State {
                gate: QuitGate::new(),
                session: None,
                delivery: None,
            }),
            quitting: Cell::new(false),
        }))
    }

    /// Asks the app of the session that now has the window `main` from now on, through
    /// `questions` and `lane`, and ends its sheets through `alerts`. The session before it
    /// has ended.
    pub(crate) fn start_session(
        &self,
        main: AnyWindowHandle,
        alerts: Controller,
        questions: QuitQuestions,
        lane: NativeEnd,
        cx: &App,
    ) {
        let driver = Rc::downgrade(&self.0);
        let answers = lane.clone();
        let answers = cx.spawn(async move |cx| {
            while let Some(answer) = answers.answer().await {
                let Some(driver) = Self::upgrade(&driver) else {
                    return;
                };
                cx.update(|cx| driver.answered(answer, cx));
            }
        });
        let replaced = self
            .0
            .state
            .borrow_mut()
            .session
            .replace(Rc::new(RunningSession {
                main,
                alerts,
                questions,
                lane,
                _answers: answers,
            }));
        debug_assert!(replaced.is_none(), "a session ends before the next starts");
    }

    /// The running session is being replaced: drops its open question, its timer and its
    /// lane. Its controller ends its sheets.
    pub(crate) fn end_session(&self) {
        drop(self.take_session());
    }

    /// The running session stopped or failed, and keeps the window and its controller:
    /// [`Self::end_session`], and Dekto's alert goes if it is up. From now on a request quits
    /// at once.
    pub(crate) fn stop_session(&self, cx: &App) {
        if let Some(session) = self.take_session() {
            session.alerts.end_quit_alert(cx);
        }
    }

    /// Resets the gate, which tells the senders that waited for its question that the app
    /// stays open, and takes the running session and its timer, which are dropped outside
    /// the lease of the state: both hold callbacks.
    fn take_session(&self) -> Option<Rc<RunningSession>> {
        let (session, delivery) = {
            let mut state = self.0.state.borrow_mut();
            state.gate.reset();
            (state.session.take(), state.delivery.take())
        };
        drop(delivery);
        self.0.exit.replies().stay_open();
        session
    }

    /// The person asked to quit: from the menu bar, a key, a status item or the platform. With
    /// nothing to ask, the app quits before this returns.
    pub(crate) fn request(&self, cx: &mut App) {
        match self.at_once(cx) {
            AtOnce::Quit => self.quit(cx),
            AtOnce::Nothing => {}
            AtOnce::Undecided => self.decide_later(cx),
        }
    }

    /// The platform asked the app to quit: has its sender wait for the decision, through
    /// `suspend`, unless nothing but quitting can come of it. The request itself follows
    /// ([`Self::system_request`]). It touches nothing of GPUI's.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn hold_sender(&self, suspend: impl FnOnce() -> Option<Waiting>) {
        let may_ask = {
            let state = self.0.state.borrow();
            let session = state.session.as_ref();
            session.is_some_and(|session| session.lane.has_handler() || !state.gate.nothing_open())
        };
        if may_ask {
            self.0.exit.replies().hold(suspend);
        }
    }

    /// Decides the platform's request, for every sender that waits. Call it in a main-thread
    /// task, with no window being updated.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn system_request(&self, cx: &mut App) {
        self.0.exit.replies().join_open();
        self.pressed(cx.background_executor().now(), cx);
    }

    /// The person asked to close the main window, which quits. Returns whether it closes
    /// now, and quits by that ([`crate::application::close_on_window_exit`]); otherwise it
    /// stays open and the gate decides in a later task. It may be called inside the window's
    /// update, as its close button calls it.
    pub(crate) fn close_requested(&self, cx: &App) -> bool {
        match self.at_once(cx) {
            AtOnce::Quit => true,
            AtOnce::Nothing => false,
            AtOnce::Undecided => {
                self.decide_later(cx);
                false
            }
        }
    }

    /// Whether a request of the person's has quit the app.
    pub(crate) fn quitting(&self) -> bool {
        self.0.quitting.get()
    }

    /// Decides a request made now, if there is nothing to ask.
    fn at_once(&self, cx: &App) -> AtOnce {
        // Final: no question can come between the decision and the platform's quit.
        if self.quitting() {
            return AtOnce::Quit;
        }
        let mut state = self.0.state.borrow_mut();
        let State { gate, session, .. } = &mut *state;
        let Some(session) = session else {
            return AtOnce::Quit;
        };
        gate.set_handler_mounted(session.lane.has_handler());
        if !gate.asks_nobody() {
            return AtOnce::Undecided;
        }
        let effect = gate.request(cx.background_executor().now(), |_| {
            unreachable!("a gate that asks nobody has no request to take back")
        });
        if effect == Effect::Quit {
            AtOnce::Quit
        } else {
            AtOnce::Nothing
        }
    }

    /// Has the gate decide a request made now in a main-thread task of its own, with no
    /// window being updated.
    fn decide_later(&self, cx: &App) {
        let pressed = cx.background_executor().now();
        let driver = self.clone();
        cx.spawn(async move |cx| cx.update(|cx| driver.pressed(pressed, cx)))
            .detach();
    }

    /// The gate decides the request made at `pressed`.
    fn pressed(&self, pressed: Instant, cx: &mut App) {
        // A later request may have quit at once, when the handler went away in between.
        if self.quitting() {
            return;
        }
        let decided = self.decide(|gate, session| {
            gate.set_handler_mounted(session.lane.has_handler());
            gate.request(pressed, |request| session.take_back(request))
        });
        match decided {
            Some((effect, session)) => self.carry_out(effect, &session, cx),
            // The session ended since: there is nothing to ask.
            None => self.quit(cx),
        }
    }

    /// The delivery time of `request` ended.
    fn delivery_ended(&self, request: QuitRequestId, cx: &mut App) {
        self.act(cx, |gate, session| {
            gate.delivery_ended(request, |request| session.take_back(request))
        });
    }

    /// The app answered.
    fn answered(&self, answer: Answer, cx: &mut App) {
        let now = cx.background_executor().now();
        self.act(cx, |gate, _| {
            gate.answered(answer.request, answer.quit, now)
        });
    }

    /// Dekto's alert `alert` ended.
    fn alert_ended(&self, alert: QuitRequestId, outcome: AlertOutcome, cx: &mut App) {
        self.act(cx, |gate, _| gate.alert_ended(alert, outcome));
    }

    /// Puts `call` to the gate and carries out its effect. Without a session it belonged to
    /// one that ended, and does nothing.
    fn act(&self, cx: &mut App, call: impl FnOnce(&mut QuitGate, &RunningSession) -> Effect) {
        if let Some((effect, session)) = self.decide(call) {
            self.carry_out(effect, &session, cx);
        }
    }

    /// Puts `call` to the gate for the running session, if there is one. If that leaves no
    /// question open and the app does not quit, the senders that waited hear that it stays.
    fn decide(
        &self,
        call: impl FnOnce(&mut QuitGate, &RunningSession) -> Effect,
    ) -> Option<(Effect, Rc<RunningSession>)> {
        let (effect, session, nothing_open) = {
            let mut state = self.0.state.borrow_mut();
            let session = state.session.clone()?;
            let effect = call(&mut state.gate, &session);
            (effect, session, state.gate.nothing_open())
        };
        if nothing_open && effect != Effect::Quit {
            self.0.exit.replies().stay_open();
        }
        Some((effect, session))
    }

    /// Carries out `effect`, decided for `session`, with the state not leased and no window
    /// being updated.
    fn carry_out(&self, effect: Effect, session: &RunningSession, cx: &mut App) {
        match effect {
            Effect::Nothing => {}
            Effect::BringForward => crate::main_window::reveal(session.main, cx),
            Effect::Quit => self.quit(cx),
            Effect::Ask(request) => {
                crate::main_window::reveal(session.main, cx);
                // Before the question, so JS finds the ended sheet's result first.
                session.alerts.end_sheet_up(cx);
                session.lane.open(request);
                (session.questions.ask)(request);
                self.time_delivery(request, cx);
            }
            Effect::Alert { alert, reason } => {
                crate::main_window::reveal(session.main, cx);
                let driver = self.clone();
                session.alerts.show_quit_alert(
                    alert,
                    reason,
                    &self.0.app_name,
                    move |alert, outcome, cx| driver.alert_ended(alert, outcome, cx),
                    cx,
                );
            }
        }
    }

    /// Ends the delivery time of `request` [`QUIT_DELIVERY`] from now.
    fn time_delivery(&self, request: QuitRequestId, cx: &App) {
        let timer = cx.background_executor().timer(QUIT_DELIVERY);
        let driver = Rc::downgrade(&self.0);
        let delivery = cx.spawn(async move |cx| {
            timer.await;
            if let Some(driver) = Self::upgrade(&driver) {
                cx.update(|cx| driver.delivery_ended(request, cx));
            }
        });
        let before = self.0.state.borrow_mut().delivery.replace(delivery);
        // The request before this one was decided, so its time, if it still runs, means nothing.
        drop(before);
    }

    fn quit(&self, cx: &mut App) {
        self.0.quitting.set(true);
        self.0.exit.quit(cx);
    }

    fn upgrade(driver: &Weak<Driver>) -> Option<Self> {
        driver.upgrade().map(Self)
    }
}
