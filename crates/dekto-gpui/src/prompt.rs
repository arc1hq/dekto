//! Native alert and file panel presentation for one window.
//!
//! The controller holds the session's one native sheet: at most one JS alert, presented
//! or deferred behind About, or one open or save panel ([`crate::file_dialog`]). The
//! shared `sheet_open` flag says that one is up. It asks GPUI for a prompt from an
//! ordinary main-thread update, never from render, layout or paint, shows a panel from
//! a task of its own, outside every update, and it delivers exactly one completion per
//! request it is handed. Native answers, receiver cancellation and window closure all
//! race through [`Controller::finish`], which accepts only the pending token, so a late
//! or duplicate answer is a no-op. A panel's answer is awaited by a task its request
//! owns, so taking the request for any reason also ends the wait for its answer.
//!
//! A panel is a sheet on the window that draws its request's root, which may be a window
//! the session opened beside the main one; that window's closure resolves the panel
//! `window_closed` and ends its sheet, and the controller goes on.
//!
//! `AppKit` neither terminates the app nor lets a closed window go while a sheet is
//! attached, so every runner quit goes through [`Controller::tear_down`] first: it
//! resolves the pending alert or panel and then ends the native sheet itself. A sheet belongs to
//! the window and an alert to a session, so a replaced session's sheet passes to the
//! next session's controller ([`Controller::retire`], [`Controller::end_inherited`]).
//!
//! Dekto's own "Quit Anyway" alert (QUIT-2) is a sheet of the same controller
//! ([`quit_alert`]). It and a question the app is about to ask take the place of a sheet
//! that is up, which [`Controller::end_sheet_up`] ends without closing the controller.

#[cfg(target_os = "macos")]
pub(crate) mod alert;
pub(crate) mod quit_alert;

use crate::application::Surface;
use crate::file_dialog::{self, Outcome, Prepared, Target};
use crate::quit_gate::AlertOutcome;
use dekto_core::{
    AlertButtonStyle, AlertDismissReason, AlertLevel, AlertRequest, AlertRequestId, AlertResult,
    AlertServiceError, HostApiError, NodeId, QuitRequestId, files::DialogKind,
};
use gpui::{App, PromptLevel, SharedString, Window, WindowHandle, WindowId};
use std::{cell::RefCell, future::Future, pin::Pin, rc::Rc};

/// Receives one completion; called with no controller borrow or entity lease held.
pub(crate) type Completion = Rc<dyn Fn(AlertRequestId, Result<AlertResult, AlertServiceError>)>;

/// The platform's eventual answer: a button index, or `None` when its sender dropped. The
/// controller first polls it in a main-thread task outside every GPUI update, and never
/// once the alert has ended, so a presenter may begin its sheet there.
pub(crate) type Answer = Pin<Box<dyn Future<Output = Option<usize>>>>;

/// Ends the native sheet one presentation attached, if it is still attached. It runs
/// outside every GPUI update: `AppKit` may call GPUI's window callbacks back from
/// inside it, and those borrow the app.
pub(crate) type EndSheet = Box<dyn FnOnce()>;

/// What a presenter hands back for one request.
pub(crate) struct Presented {
    /// The platform's eventual answer.
    pub(crate) answer: Answer,
    /// Ends the native sheet early; `None` when the platform attached no sheet the
    /// controller can end, such as GPUI's test window.
    pub(crate) end_sheet: Option<EndSheet>,
}

/// Requests one native prompt. Production uses [`native`]; tests substitute a seam that
/// can cancel or answer out of range, which GPUI's test platform cannot.
pub(crate) type Presenter = Rc<dyn Fn(Spec, &mut Window, &mut App) -> Presented>;

/// One button of a prompt: GPUI's two kinds that Dekto uses, and the two its prompt cannot
/// show.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PromptButton {
    /// An ordinary button.
    Other(SharedString),
    /// An ordinary button that Return answers, wherever it stands.
    Preferred(SharedString),
    /// The button Escape answers.
    Cancel(SharedString),
    /// A button whose action cannot be undone.
    Destructive(SharedString),
}

impl PromptButton {
    pub(crate) fn label(&self) -> &SharedString {
        match self {
            Self::Other(label)
            | Self::Preferred(label)
            | Self::Cancel(label)
            | Self::Destructive(label) => label,
        }
    }

    pub(crate) fn is_cancel(&self) -> bool {
        matches!(self, Self::Cancel(_))
    }

    /// The nearest button GPUI's prompt has.
    fn gpui(&self) -> gpui::PromptButton {
        let label = self.label().clone();
        if self.is_cancel() {
            gpui::PromptButton::Cancel(label)
        } else {
            gpui::PromptButton::Other(label)
        }
    }
}

/// One request's display data.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spec {
    pub(crate) level: PromptLevel,
    pub(crate) title: String,
    pub(crate) detail: Option<String>,
    pub(crate) buttons: Vec<PromptButton>,
    pub(crate) focus: Focus,
}

/// Where the keyboard focus starts in a prompt, and so which button Space answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    /// Where GPUI's prompt puts it: on macOS the last button that is neither first nor
    /// cancel-style. An alert of Dekto's own keeps to that, but never starts on a
    /// destructive button while there is another (HUE-1).
    Gpui,
    /// On the cancel-style button, for a prompt nobody asked for at the moment it shows.
    Cancel,
}

/// Splits an owned request into its routing data and its display data, in button order.
pub(crate) fn split(request: AlertRequest) -> (AlertRequestId, NodeId, Spec) {
    let level = match request.level {
        AlertLevel::Info => PromptLevel::Info,
        AlertLevel::Warning => PromptLevel::Warning,
        AlertLevel::Critical => PromptLevel::Critical,
    };
    let buttons = request
        .buttons
        .into_iter()
        .map(|button| match button.style {
            AlertButtonStyle::Default => PromptButton::Other(button.text.into()),
            AlertButtonStyle::Preferred => PromptButton::Preferred(button.text.into()),
            AlertButtonStyle::Cancel => PromptButton::Cancel(button.text.into()),
            AlertButtonStyle::Destructive => PromptButton::Destructive(button.text.into()),
        })
        .collect();
    (
        request.id,
        request.root,
        Spec {
            level,
            title: request.title,
            detail: request.message,
            buttons,
            focus: Focus::Gpui,
        },
    )
}

/// Presents through GPUI's default prompt builder (an `NSAlert` sheet on macOS), and on
/// macOS what that one cannot show through Dekto's own `NSAlert` (`prompt::alert`).
pub(crate) fn native() -> Presenter {
    Rc::new(|spec, window, cx| {
        #[cfg(target_os = "macos")]
        if alert::is_needed(&spec)
            && let Some(presented) = alert::macos::present(&spec, window)
        {
            return presented;
        }
        let buttons: Vec<_> = spec.buttons.iter().map(PromptButton::gpui).collect();
        let receiver = window.prompt(
            spec.level,
            &spec.title,
            spec.detail.as_deref(),
            &buttons,
            cx,
        );
        Presented {
            answer: Box::pin(async move { receiver.await.ok() }),
            end_sheet: end_sheet(window),
        }
    })
}

/// How this platform ends a window's attached sheet, if it attaches one. The file
/// panels end theirs this way too.
#[cfg(target_os = "macos")]
pub(crate) fn end_sheet(window: &Window) -> Option<EndSheet> {
    macos::end_sheet(window)
}

/// How this platform ends a window's attached sheet, if it attaches one.
#[cfg(not(target_os = "macos"))]
fn end_sheet(_: &Window) -> Option<EndSheet> {
    None
}

/// Maps a platform answer onto the request it belongs to. A canceled receiver means the
/// window closed if it is gone, and a native cancellation otherwise.
fn result(
    answer: Option<usize>,
    buttons: usize,
    window_live: bool,
) -> Result<AlertResult, AlertServiceError> {
    match answer {
        Some(index) if index < buttons => Ok(AlertResult::Button { index }),
        Some(_) => Err(AlertServiceError::InvalidButton),
        None => Ok(AlertResult::Dismissed {
            reason: if window_live {
                AlertDismissReason::NativeCancelled
            } else {
                AlertDismissReason::WindowClosed
            },
        }),
    }
}

const CLOSED: Result<AlertResult, AlertServiceError> = Ok(AlertResult::Dismissed {
    reason: AlertDismissReason::WindowClosed,
});

struct Pending {
    id: AlertRequestId,
    /// Owns the wait for the platform answer; dropping it cancels the wait.
    wait: Option<gpui::Task<()>>,
}

/// The open or save panel a request is showing.
struct Dialog {
    kind: DialogKind,
    complete: file_dialog::Completion,
    /// The window the panel is a sheet on.
    window: WindowHandle<Surface>,
    /// Owns the panel's showing and the wait for its answer; dropping it cancels both,
    /// so a running wait always belongs to the pending request.
    wait: Option<gpui::Task<()>>,
}

/// Which alert a prompt shows.
#[derive(Clone, Copy)]
enum Showing {
    /// The JS alert of this request.
    App(AlertRequestId),
    About,
    /// Dekto's own alert of this identity.
    Quit(QuitRequestId),
}

/// Everything that was up or waiting on one controller, taken from it at once.
struct Up {
    pending: Option<Pending>,
    dialog: Option<Dialog>,
    deferred: Option<AlertRequest>,
    about_wait: Option<gpui::Task<()>>,
    quit_alert: Option<quit_alert::QuitAlert>,
}

impl Up {
    /// Gives each request of the app the result a closed window gives. The waits for
    /// native answers end, and Dekto's alert, dropped here, reports that it ended. Call
    /// it with no borrow of the state held.
    fn close(self, completion: &Completion) {
        let Self {
            pending,
            dialog,
            deferred,
            about_wait,
            quit_alert,
        } = self;
        drop((about_wait, quit_alert));
        if let Some(Pending { id, wait }) = pending {
            completion(id, CLOSED);
            drop(wait);
        }
        if let Some(request) = deferred {
            completion(request.id, CLOSED);
        }
        if let Some(dialog) = dialog {
            (dialog.complete)(Err(HostApiError::WindowClosed));
            drop(dialog.wait);
        }
    }
}

struct State {
    pending: Option<Pending>,
    dialog: Option<Dialog>,
    about: bool,
    about_wait: Option<gpui::Task<()>>,
    deferred: Option<AlertRequest>,
    /// Dekto's own alert, from the moment it is asked for until its end is reported.
    quit_alert: Option<quit_alert::QuitAlert>,
    /// Ends the sheet of the latest presentation until its answer arrives. It outlives
    /// a pending request that window closure finished, because `AppKit` keeps the sheet
    /// attached to a closed window and then will not terminate.
    sheet: Option<EndSheet>,
    /// Sheets left to end: those replaced sessions left attached, that of a panel whose
    /// window closed and those [`Controller::end_sheet_up`] ends. Each is ended once by
    /// whichever comes first: its own task, the showing of Dekto's alert, a teardown or a
    /// later controller that inherits it in turn.
    inherited: Vec<EndSheet>,
    /// Set once by the window-closed observer, by teardown or by retirement; later
    /// requests resolve `window_closed` without presenting.
    closed: bool,
    /// Watches for the closure of the main window and of the window a panel is on. Its
    /// callback holds the controller: retirement breaks that cycle, and the app's end
    /// does otherwise.
    closure: Option<gpui::Subscription>,
}

impl State {
    /// Takes the work ending every native sheet this controller answers for.
    fn take_sheets(&mut self) -> Vec<EndSheet> {
        let mut sheets = std::mem::take(&mut self.inherited);
        sheets.extend(self.sheet.take());
        sheets
    }

    /// Whether a sheet of this session is up or being shown: an alert, About, a panel or
    /// Dekto's own alert.
    fn sheet_up(&self) -> bool {
        self.pending.is_some() || self.about || self.dialog.is_some() || self.quit_alert.is_some()
    }

    /// Takes everything that is up or waiting. The native sheet stays in its slot.
    fn take_up(&mut self) -> Up {
        self.about = false;
        Up {
            pending: self.pending.take(),
            dialog: self.dialog.take(),
            deferred: self.deferred.take(),
            about_wait: self.about_wait.take(),
            quit_alert: self.quit_alert.take(),
        }
    }
}

/// What a retired controller leaves to settle.
pub(crate) struct Retired {
    /// The work that ends the native sheets still attached, for the next session's
    /// controller.
    pub(crate) sheets: Vec<EndSheet>,
    /// The completion of a panel request that was up, still owed its one answer.
    pub(crate) dialog: Option<file_dialog::Completion>,
}

/// Native-sheet controller for one session of one window: its alerts, its About sheet,
/// its file panels and Dekto's own alert over it. Cloning shares the same state.
#[derive(Clone)]
pub(crate) struct Controller {
    window: WindowHandle<Surface>,
    root: NodeId,
    presenter: Presenter,
    panel: Rc<dyn file_dialog::Panel>,
    completion: Completion,
    state: Rc<RefCell<State>>,
    sheet_open: Rc<std::cell::Cell<bool>>,
    #[cfg(test)]
    pub(crate) invocations: Rc<std::cell::Cell<usize>>,
}

impl Controller {
    /// [`Controller::install_with`] with the platform's file panel, for the harnesses
    /// that never show one. Production passes the session's panel to `install_with`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install(
        cx: &App,
        window: WindowHandle<Surface>,
        root: NodeId,
        presenter: Presenter,
        completion: Completion,
    ) -> Self {
        Self::install_with(
            cx,
            window,
            root,
            presenter,
            file_dialog::native(),
            completion,
        )
    }

    /// A controller for `window`, whose registered native root is `root`, showing file
    /// panels through `panel`. Observes the window's closure, and that of the window a
    /// panel is on, so a pending alert or panel resolves `window_closed` without waiting
    /// for the platform.
    pub(crate) fn install_with(
        cx: &App,
        window: WindowHandle<Surface>,
        root: NodeId,
        presenter: Presenter,
        panel: Rc<dyn file_dialog::Panel>,
        completion: Completion,
    ) -> Self {
        let controller = Self {
            window,
            root,
            presenter,
            panel,
            completion,
            state: Rc::new(RefCell::new(State {
                pending: None,
                dialog: None,
                about: false,
                about_wait: None,
                deferred: None,
                quit_alert: None,
                sheet: None,
                inherited: Vec::new(),
                closed: false,
                closure: None,
            })),
            sheet_open: window
                .read(cx)
                .map(|surface| surface.core.read(cx).sheet_open.clone())
                .unwrap_or_default(),
            #[cfg(test)]
            invocations: Rc::default(),
        };
        if let Ok(surface) = window.read(cx) {
            surface
                .core
                .read(cx)
                .alerts
                .replace(Some(controller.clone()));
        }
        let observer = controller.clone();
        let id = window.window_id();
        let closure = cx.on_window_closed(move |cx, closed| {
            if closed == id {
                observer.window_closed();
                observer.notify(cx);
            } else {
                observer.target_closed(closed, cx);
            }
        });
        controller.state.borrow_mut().closure = Some(closure);
        controller
    }

    /// Makes this the controller of `session`, which its window did not have when it was
    /// installed.
    pub(crate) fn serve(&self, session: &mut crate::session_core::SessionCore) {
        session.sheet_open = self.sheet_open.clone();
        session.alerts.replace(Some(self.clone()));
    }

    /// Presents `request`, or completes it at once when it cannot be presented: the
    /// window has closed (`window_closed`), it names another root, or another alert or
    /// a file panel is still pending (`submission`). Never invokes a second prompt while
    /// one is pending.
    pub(crate) fn open(&self, request: AlertRequest, cx: &mut App) {
        {
            let mut state = self.state.borrow_mut();
            if state.about && !state.closed && request.root == self.root && state.deferred.is_none()
            {
                state.deferred = Some(request);
                return;
            }
        }
        let (id, root, spec) = split(request);
        let refusal = {
            let mut state = self.state.borrow_mut();
            if state.closed {
                Some(CLOSED)
            } else if root != self.root || state.sheet_up() {
                Some(Err(AlertServiceError::Submission))
            } else {
                state.pending = Some(Pending { id, wait: None });
                None
            }
        };
        if let Some(refusal) = refusal {
            (self.completion)(id, refusal);
            return;
        }
        self.sheet_open.set(true);
        self.present(Showing::App(id), spec, cx);
    }

    /// Shows the open or save panel `pending` asks for, as a sheet on the window that
    /// draws its root ([`Target`]), or completes it at once when it cannot be shown:
    /// `window_closed` once the main window closed or the controller was torn down, each
    /// refusal of [`file_dialog::admit`], then `busy` while an alert, About or another
    /// panel is up. The panel is shown from a later main-thread task, outside every GPUI
    /// update; its answer is admitted to the session's file handles
    /// ([`file_dialog::resolve`]) only while the request is still pending, its window
    /// and the main window open and the session running (`stopped` otherwise).
    pub(crate) fn open_dialog(&self, pending: file_dialog::Pending, cx: &mut App) {
        let file_dialog::Pending {
            request,
            stopped,
            complete,
        } = pending;
        let admitted = if self.state.borrow().closed {
            Err(HostApiError::WindowClosed)
        } else {
            self.window
                .read(cx)
                .map_or(Err(HostApiError::WindowClosed), |surface| {
                    file_dialog::admit(surface.core.read(cx), &request, &stopped)
                })
        };
        let target = match admitted {
            Ok(_) if self.state.borrow().sheet_up() => Err(HostApiError::Busy),
            admitted => admitted,
        };
        let window = match target {
            Ok(Target::Main) => self.window,
            Ok(Target::Beside(window)) => window,
            Err(refusal) => {
                complete(Err(refusal));
                return;
            }
        };
        self.state.borrow_mut().dialog = Some(Dialog {
            kind: request.kind.clone(),
            complete,
            window,
            wait: None,
        });
        self.sheet_open.set(true);
        if window == self.window {
            crate::main_window::reveal_for_sheet(window.into(), cx);
        }
        let panel = self.panel.clone();
        let prepared = window.update(cx, |surface, window, cx| {
            sheet_takes_input(surface, cx);
            panel.prepare(window)
        });
        let Ok(Prepared { begin, end_sheet }) = prepared else {
            self.close_dialog(HostApiError::WindowClosed);
            return;
        };
        // The main window withdraws its gated items too.
        if window != self.window {
            self.notify(cx);
        }
        let replaced = {
            let mut state = self.state.borrow_mut();
            debug_assert!(
                state.sheet.is_none(),
                "only a closed controller keeps an unanswered sheet, and it presents no more"
            );
            std::mem::replace(&mut state.sheet, end_sheet)
        };
        drop(replaced);
        let controller = self.clone();
        let kind = request.kind;
        let wait = cx.spawn(async move |cx| {
            let answer = begin(kind, cx);
            let outcome = answer.await;
            // The platform answered, so it has ended its sheet itself.
            let answered = controller.state.borrow_mut().sheet.take();
            drop(answered);
            cx.update(|cx| controller.answer_dialog(outcome, cx));
            cx.update(|cx| {
                controller.notify(cx);
                // The window beside the main one draws its gated items again too.
                if window != controller.window {
                    let _ = window.update(cx, |_, _, cx| cx.notify());
                }
            });
        });
        // Nothing ran between taking the request and here, so it is still pending; were
        // it not, the dropped wait would never be polled.
        if let Some(dialog) = self.state.borrow_mut().dialog.as_mut() {
            dialog.wait = Some(wait);
        }
    }

    /// Takes the pending panel request, if any.
    fn take_dialog(&self) -> Option<Dialog> {
        self.state.borrow_mut().dialog.take()
    }

    /// Completes the pending panel request with the panel's `outcome`, admitting its
    /// choice under the session's file handles. Only that request's own wait calls it.
    fn answer_dialog(&self, outcome: Outcome, cx: &App) {
        let Some(dialog) = self.take_dialog() else {
            return;
        };
        self.sheet_open.set(false);
        let result = match self.window.read(cx) {
            Ok(surface) => {
                let core = surface.core.read(cx);
                if core.failed {
                    Err(HostApiError::Stopped)
                } else {
                    let mut grants = core
                        .dropped_files
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let reveal = core.clipboard.policy.reveal_picked_paths;
                    file_dialog::resolve(&dialog.kind, outcome, &mut grants, reveal)
                }
            }
            Err(_) => Err(HostApiError::WindowClosed),
        };
        (dialog.complete)(result);
        drop(dialog.wait);
    }

    /// Completes the pending panel request, if any, with `error`, admitting nothing.
    fn close_dialog(&self, error: HostApiError) {
        if let Some(dialog) = self.take_dialog() {
            self.sheet_open.set(false);
            (dialog.complete)(Err(error));
            drop(dialog.wait);
        }
    }

    /// Completes the pending panel request, if any, `window_closed`.
    fn close_pending_dialog(&self) {
        self.close_dialog(HostApiError::WindowClosed);
    }

    /// Presents a native-owned About sheet without allocating a JS request token.
    pub(crate) fn about(&self, app_name: &str, cx: &mut App) {
        {
            let mut state = self.state.borrow_mut();
            if state.closed || self.sheet_open.get() {
                return;
            }
            state.about = true;
        }
        self.sheet_open.set(true);
        self.present(
            Showing::About,
            Spec {
                level: PromptLevel::Info,
                title: app_name.to_owned(),
                detail: Some("Built with Dekto".to_owned()),
                buttons: vec![PromptButton::Other("OK".into())],
                focus: Focus::Gpui,
            },
            cx,
        );
    }

    fn notify(&self, cx: &mut App) {
        let _ = self.window.update(cx, |_, _, cx| cx.notify());
    }

    fn present(&self, showing: Showing, spec: Spec, cx: &mut App) {
        crate::main_window::reveal_for_sheet(self.window.into(), cx);
        let buttons = spec.buttons.len();
        let presenter = self.presenter.clone();
        #[cfg(test)]
        let invocations = self.invocations.clone();
        let answer = self.window.update(cx, |surface, window, cx| {
            sheet_takes_input(surface, cx);
            test_count!(invocations);
            presenter(spec, window, cx)
        });
        let Ok(Presented { answer, end_sheet }) = answer else {
            match showing {
                Showing::App(id) => {
                    self.finish(id, CLOSED);
                }
                Showing::About => self.finish_about(cx),
                Showing::Quit(alert) => self.finish_quit_alert(alert, AlertOutcome::NotShown),
            }
            return;
        };
        let replaced = {
            let mut state = self.state.borrow_mut();
            debug_assert!(
                state.sheet.is_none(),
                "only a closed controller keeps an unanswered sheet, and it presents no more"
            );
            std::mem::replace(&mut state.sheet, end_sheet)
        };
        drop(replaced);
        let controller = self.clone();
        let wait = cx.spawn(async move |cx| {
            let answer = answer.await;
            // The platform answered, so it has ended its sheet itself. Released after
            // the borrow: the work may hold the last reference to a native window.
            let answered = controller.state.borrow_mut().sheet.take();
            drop(answered);
            let window_live = cx.update(|cx| controller.window.update(cx, |_, _, _| ()).is_ok());
            match showing {
                Showing::App(id) => {
                    controller.finish(id, result(answer, buttons, window_live));
                }
                Showing::About => cx.update(|cx| controller.finish_about(cx)),
                Showing::Quit(alert) => {
                    controller.finish_quit_alert(alert, quit_alert::outcome(answer));
                }
            }
            cx.update(|cx| controller.notify(cx));
        });
        let mut state = self.state.borrow_mut();
        match showing {
            Showing::App(id) => {
                if let Some(pending) = state.pending.as_mut().filter(|pending| pending.id == id) {
                    pending.wait = Some(wait);
                }
            }
            Showing::About => state.about_wait = Some(wait),
            Showing::Quit(alert) => {
                if let Some(up) = state.quit_alert.as_mut().filter(|up| up.is(alert)) {
                    up.await_answer(wait);
                }
            }
        }
    }

    fn finish_about(&self, cx: &mut App) {
        let (wait, deferred) = {
            let mut state = self.state.borrow_mut();
            state.about = false;
            (state.about_wait.take(), state.deferred.take())
        };
        self.sheet_open.set(false);
        drop(wait);
        if let Some(request) = deferred {
            self.open(request, cx);
        }
        self.notify(cx);
    }

    /// Completes `id` if it is the pending alert and reports whether it was. A stale or
    /// repeated token changes nothing and delivers nothing.
    pub(crate) fn finish(
        &self,
        id: AlertRequestId,
        result: Result<AlertResult, AlertServiceError>,
    ) -> bool {
        let taken = {
            let mut state = self.state.borrow_mut();
            if state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.id == id)
            {
                state.pending.take()
            } else {
                None
            }
        };
        let Some(pending) = taken else {
            return false;
        };
        self.sheet_open.set(false);
        (self.completion)(id, result);
        // Dropped after delivery; when this runs inside the wait itself, GPUI drops the
        // future after the current poll.
        drop(pending.wait);
        true
    }

    /// Ends this window's alert and panel work so the app can quit, then runs `then`:
    /// resolves the pending alert or panel `window_closed`, refuses later requests the
    /// same way, has Dekto's own alert report that it ended, and ends a native sheet
    /// still attached. A sheet is ended in a later main-thread task, outside every GPUI
    /// update and after GPUI's own deferred `beginSheet`, and `then` runs after it; with
    /// no sheet to end, `then` runs before this returns. Once the request is resolved,
    /// the native answer that ending the sheet produces is stale and delivers nothing.
    /// Calling it again only runs `then`.
    pub(crate) fn tear_down(&self, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
        let (up, sheets) = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            (state.take_up(), state.take_sheets())
        };
        self.sheet_open.set(false);
        up.close(&self.completion);
        self.notify(cx);
        if sheets.is_empty() {
            then(cx);
        } else {
            cx.spawn(async move |cx| {
                for end_sheet in sheets {
                    end_sheet();
                }
                cx.update(then);
            })
            .detach();
        }
    }

    /// Ends the sheet that is up, if one is, and goes on serving the session: the app's
    /// alert or panel resolves `window_closed` before this returns, as a quit resolves it,
    /// an alert waiting behind About does too, and Dekto's own alert reports
    /// [`AlertOutcome::Ended`]. The native sheet ends in a later main-thread task, before
    /// any sheet asked for after this call begins, so the next one may be asked for at
    /// once. It may be called inside an update of any window.
    pub(crate) fn end_sheet_up(&self, cx: &App) {
        if self.state.borrow().sheet_up() {
            self.replace_sheet_up(None, cx);
        }
    }

    /// Puts Dekto's alert `next`, or nothing, in the place of whatever is up, which ends
    /// as [`Controller::end_sheet_up`] says. `next` is in place before the app hears of
    /// it, so nothing the app does then comes between.
    fn replace_sheet_up(&self, next: Option<quit_alert::QuitAlert>, cx: &App) {
        let next_up = next.is_some();
        let (up, sheets_left) = {
            let mut state = self.state.borrow_mut();
            let up = state.take_up();
            state.quit_alert = next;
            let sheet = state.sheet.take();
            state.inherited.extend(sheet);
            (up, !state.inherited.is_empty())
        };
        self.sheet_open.set(next_up);
        let beside = up
            .dialog
            .as_ref()
            .map(|dialog| dialog.window)
            .filter(|window| *window != self.window);
        up.close(&self.completion);
        if sheets_left {
            self.end_sheets_later(cx);
        }
        let controller = self.clone();
        // Not now: the caller may be inside an update of one of these windows. They offer
        // the menu items a sheet withdraws again.
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                controller.notify(cx);
                if let Some(window) = beside {
                    let _ = window.update(cx, |_, _, cx| cx.notify());
                }
            });
        })
        .detach();
    }

    /// Ends this controller's work because its session is being replaced in the same
    /// window: nothing more is delivered for a pending, deferred or About alert, Dekto's
    /// own alert reports that it ended, and later requests are refused. Returns the work
    /// that ends the native sheets still attached, for the next session's controller, and
    /// the completion of a panel request that was up, which the caller completes
    /// `window_closed` outside its update.
    pub(crate) fn retire(&self) -> Retired {
        let (mut up, sheets, closure) = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            (state.take_up(), state.take_sheets(), state.closure.take())
        };
        self.sheet_open.set(false);
        let dialog = up.dialog.take();
        drop((up, closure));
        let dialog = dialog.map(|dialog| {
            drop(dialog.wait);
            dialog.complete
        });
        Retired { sheets, dialog }
    }

    /// Whether this controller takes no more requests.
    pub(crate) fn closed(&self) -> bool {
        self.state.borrow().closed
    }

    /// Takes over `sheets` and ends them in a later main-thread task, outside every GPUI
    /// update: the sheets a replaced session left attached, or the sheet of a panel whose
    /// window closed. A teardown that comes first ends them instead, and a retirement
    /// hands them to the next controller.
    pub(crate) fn end_inherited(&self, sheets: Vec<EndSheet>, cx: &App) {
        if sheets.is_empty() {
            return;
        }
        self.state.borrow_mut().inherited.extend(sheets);
        self.end_sheets_later(cx);
    }

    /// Ends the sheets left to end in a later main-thread task, unless something else
    /// ends them first.
    fn end_sheets_later(&self, cx: &App) {
        let state = Rc::downgrade(&self.state);
        cx.spawn(async move |_| {
            let Some(state) = state.upgrade() else {
                return;
            };
            let sheets = std::mem::take(&mut state.borrow_mut().inherited);
            for end_sheet in sheets {
                end_sheet();
            }
        })
        .detach();
    }

    /// Resolves the pending panel `window_closed` when `closed` is the window beside the
    /// main one it is a sheet on, and ends that sheet as a replaced session's sheet is
    /// ended ([`Controller::end_inherited`]): `AppKit` keeps it attached to the closed
    /// window. Later requests are still taken.
    fn target_closed(&self, closed: WindowId, cx: &mut App) {
        let sheet = {
            let mut state = self.state.borrow_mut();
            let on_closed = state
                .dialog
                .as_ref()
                .is_some_and(|dialog| dialog.window.window_id() == closed);
            if !on_closed {
                return;
            }
            // While a panel is pending no other sheet is presented, so the slot holds
            // its sheet, if the platform attached one.
            state.sheet.take()
        };
        self.close_pending_dialog();
        self.end_inherited(sheet.into_iter().collect(), cx);
        self.notify(cx);
    }

    fn window_closed(&self) {
        let up = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            state.take_up()
        };
        self.sheet_open.set(false);
        up.close(&self.completion);
    }
}

/// A sheet takes the window's input, as deactivation does: dismisses a shown or pending
/// tooltip and ends held presses and drag sessions.
fn sheet_takes_input(surface: &mut Surface, cx: &mut gpui::Context<Surface>) {
    surface.renderer.hide_tooltip(false);
    surface.cancel_press(cx);
    surface.renderer.cancel_reorder();
    surface.arm_tooltip_timer(cx);
    cx.notify();
}

#[cfg(target_os = "macos")]
mod macos {
    use super::EndSheet;
    use crate::appkit::native_window;
    use gpui::Window;
    use objc2_app_kit::NSModalResponse;

    /// The code a teardown ends the sheet with. GPUI's completion converts the answer
    /// with `try_into::<usize>().unwrap()` (`gpui_macos/src/window.rs:1791`), so a
    /// negative code, such as the `NSModalResponseStop` that bare `endSheet:` answers,
    /// would panic; this one converts. It also exceeds every button tag GPUI assigns
    /// (`setTag(ix)`, `window.rs:1770`), so even a delivered answer would map to
    /// `invalid_button`, never to a button. The controller resolves the request
    /// before ending the sheet, so in practice GPUI's send finds no receiver and is
    /// discarded (`let _ = done_tx.send(..)`).
    const TEARDOWN_RESPONSE: NSModalResponse = NSModalResponse::MAX;

    /// Finds this window's `NSWindow` now and, when the returned work runs, ends the
    /// sheet attached to it then, if any. Holding the window keeps the work valid after
    /// GPUI removes the window and closes it. `None` for a window without an `AppKit`
    /// view, such as GPUI's test window.
    pub(super) fn end_sheet(window: &Window) -> Option<EndSheet> {
        let native = native_window(window)?.window;
        Some(Box::new(move || {
            // Both calls are safe in objc2-app-kit 0.3.2 (NSWindow.rs:1609, 1619); a
            // `Retained<NSWindow>` is not `Send`, so this runs on the main thread.
            if let Some(sheet) = native.attachedSheet() {
                native.endSheet_returnCode(&sheet, TEARDOWN_RESPONSE);
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_map_by_index_range_and_window_liveness() {
        assert_eq!(
            result(Some(1), 2, true),
            Ok(AlertResult::Button { index: 1 })
        );
        assert_eq!(
            result(Some(2), 2, true),
            Err(AlertServiceError::InvalidButton)
        );
        assert_eq!(
            result(Some(usize::MAX), 3, false),
            Err(AlertServiceError::InvalidButton)
        );
        assert_eq!(
            result(None, 2, true),
            Ok(AlertResult::Dismissed {
                reason: AlertDismissReason::NativeCancelled
            })
        );
        assert_eq!(result(None, 2, false), CLOSED);
    }
}
