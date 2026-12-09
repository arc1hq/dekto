//! Native alert and file panel presentation for one window.
//!
//! The controller holds the session's one native sheet: at most one JS alert, presented
//! or deferred behind About, or one open or save panel ([`crate::file_dialog`]). The
//! shared `sheet_open` flag says that one is up. It asks GPUI for a prompt from an
//! ordinary main-thread update, never from render, layout or paint, shows a panel from
//! a task of its own, outside every update, and it delivers exactly one completion per
//! request it is handed. Native answers, receiver cancellation and window closure all
//! race through [`Controller::finish`], which accepts only the pending token, so a late
//! or duplicate answer is a no-op; a panel's answer is accepted only while its own
//! request is pending.
//!
//! `AppKit` neither terminates the app nor lets a closed window go while a sheet is
//! attached, so every runner quit goes through [`Controller::tear_down`] first: it
//! resolves the pending alert or panel and then ends the native sheet itself. A sheet belongs to
//! the window and an alert to a session, so a replaced session's sheet passes to the
//! next session's controller ([`Controller::retire`], [`Controller::end_inherited`]).

use crate::application::Surface;
use crate::file_dialog::{self, Outcome, Prepared};
use dekto_core::{
    AlertButtonStyle, AlertDismissReason, AlertLevel, AlertRequest, AlertRequestId, AlertResult,
    AlertServiceError, HostApiError, NodeId, files::DialogKind,
};
use gpui::{App, PromptButton, PromptLevel, Window, WindowHandle};
use std::{cell::RefCell, future::Future, pin::Pin, rc::Rc};

/// Receives one completion; called with no controller borrow or entity lease held.
pub(crate) type Completion = Rc<dyn Fn(AlertRequestId, Result<AlertResult, AlertServiceError>)>;

/// The platform's eventual answer: a button index, or `None` when its sender dropped.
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

/// The GPUI form of one request's display data.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spec {
    pub(crate) level: PromptLevel,
    pub(crate) title: String,
    pub(crate) detail: Option<String>,
    pub(crate) buttons: Vec<PromptButton>,
}

/// Splits an owned request into its routing data and its display data, in button order.
fn split(request: AlertRequest) -> (AlertRequestId, NodeId, Spec) {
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
            AlertButtonStyle::Cancel => PromptButton::Cancel(button.text.into()),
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
        },
    )
}

/// Presents through GPUI's default prompt builder (an `NSAlert` sheet on macOS).
pub(crate) fn native() -> Presenter {
    Rc::new(|spec, window, cx| {
        let receiver = window.prompt(
            spec.level,
            &spec.title,
            spec.detail.as_deref(),
            &spec.buttons,
            cx,
        );
        Presented {
            answer: Box::pin(async move { receiver.await.ok() }),
            end_sheet: end_sheet(window),
        }
    })
}

/// How this platform ends a window's attached sheet, if it attaches one.
#[cfg(target_os = "macos")]
fn end_sheet(window: &Window) -> Option<EndSheet> {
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
    /// This request's identity, which its own task compares; every request gets a new
    /// one.
    ticket: Rc<()>,
    kind: DialogKind,
    complete: file_dialog::Completion,
    /// Owns the panel's showing and the wait for its answer; dropping it cancels both.
    wait: Option<gpui::Task<()>>,
}

struct State {
    pending: Option<Pending>,
    dialog: Option<Dialog>,
    about: bool,
    about_wait: Option<gpui::Task<()>>,
    deferred: Option<AlertRequest>,
    /// Ends the sheet of the latest presentation until its answer arrives. It outlives
    /// a pending request that window closure finished, because `AppKit` keeps the sheet
    /// attached to a closed window and then will not terminate.
    sheet: Option<EndSheet>,
    /// Sheets replaced sessions left attached, each ended once by whichever comes first:
    /// their own task, a teardown or a later controller that inherits them in turn.
    inherited: Vec<EndSheet>,
    /// Set once by the window-closed observer, by teardown or by retirement; later
    /// requests resolve `window_closed` without presenting.
    closed: bool,
    /// Watches for the window's closure. Its callback holds the controller: retirement
    /// breaks that cycle, and the app's end does otherwise.
    closure: Option<gpui::Subscription>,
}

impl State {
    /// Takes the work ending every native sheet this controller answers for.
    fn take_sheets(&mut self) -> Vec<EndSheet> {
        let mut sheets = std::mem::take(&mut self.inherited);
        sheets.extend(self.sheet.take());
        sheets
    }

    /// Whether a sheet of this session is up or being shown: an alert, About or a panel.
    fn sheet_up(&self) -> bool {
        self.pending.is_some() || self.about || self.dialog.is_some()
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

/// Native-sheet controller for one session of one window: its alerts, its About sheet
/// and its file panels. Cloning shares the same state.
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
    /// A controller for `window`, whose registered native root is `root`, with the
    /// platform's file panel. Observes the window's closure so a pending alert or panel
    /// resolves `window_closed` without waiting for the platform.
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

    /// [`Controller::install`] showing file panels through `panel`.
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
        self.present(Some(id), spec, cx);
    }

    /// Shows the open or save panel `pending` asks for, as a sheet on the main window,
    /// or completes it at once when it cannot be shown: `window_closed` once the window
    /// closed or the controller was torn down, each refusal of [`file_dialog::admit`],
    /// then `busy` while an alert, About or another panel is up. The panel is shown from
    /// a later main-thread task, outside every GPUI update; its answer is admitted to
    /// the session's file handles ([`file_dialog::resolve`]) only while the request is
    /// still pending, the window open and the session running (`stopped` otherwise).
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
        let refusal = admitted
            .err()
            .or_else(|| self.state.borrow().sheet_up().then_some(HostApiError::Busy));
        if let Some(refusal) = refusal {
            complete(Err(refusal));
            return;
        }
        let ticket = Rc::new(());
        self.state.borrow_mut().dialog = Some(Dialog {
            ticket: ticket.clone(),
            kind: request.kind.clone(),
            complete,
            wait: None,
        });
        self.sheet_open.set(true);
        let panel = self.panel.clone();
        let prepared = self.window.update(cx, |surface, window, cx| {
            sheet_takes_input(surface, cx);
            panel.prepare(window)
        });
        let Ok(Prepared { begin, end_sheet }) = prepared else {
            self.close_dialog(&ticket, HostApiError::WindowClosed);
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
        let own = ticket.clone();
        let kind = request.kind;
        let wait = cx.spawn(async move |cx| {
            let answer = begin(kind, cx);
            let outcome = answer.await;
            // The platform answered, so it has ended its sheet itself.
            let answered = controller.state.borrow_mut().sheet.take();
            drop(answered);
            cx.update(|cx| controller.answer_dialog(&own, outcome, cx));
            cx.update(|cx| controller.notify(cx));
        });
        let mut state = self.state.borrow_mut();
        if let Some(dialog) = state
            .dialog
            .as_mut()
            .filter(|dialog| Rc::ptr_eq(&dialog.ticket, &ticket))
        {
            dialog.wait = Some(wait);
        }
    }

    /// Takes the panel request `ticket` names, if it is still pending.
    fn take_dialog(&self, ticket: &Rc<()>) -> Option<Dialog> {
        let mut state = self.state.borrow_mut();
        let current = state
            .dialog
            .as_ref()
            .is_some_and(|dialog| Rc::ptr_eq(&dialog.ticket, ticket));
        current.then(|| state.dialog.take()).flatten()
    }

    /// Completes the panel request `ticket` names with the panel's `outcome`, admitting
    /// its choice under the session's file handles. A stale ticket delivers nothing.
    fn answer_dialog(&self, ticket: &Rc<()>, outcome: Outcome, cx: &App) {
        let Some(dialog) = self.take_dialog(ticket) else {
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

    /// Completes the panel request `ticket` names with `error`, admitting nothing.
    fn close_dialog(&self, ticket: &Rc<()>, error: HostApiError) {
        if let Some(dialog) = self.take_dialog(ticket) {
            self.sheet_open.set(false);
            (dialog.complete)(Err(error));
            drop(dialog.wait);
        }
    }

    /// Completes the pending panel request, if any, `window_closed`.
    fn close_pending_dialog(&self) {
        let ticket = self
            .state
            .borrow()
            .dialog
            .as_ref()
            .map(|dialog| dialog.ticket.clone());
        if let Some(ticket) = ticket {
            self.close_dialog(&ticket, HostApiError::WindowClosed);
        }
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
            None,
            Spec {
                level: PromptLevel::Info,
                title: app_name.to_owned(),
                detail: Some("Built with Dekto".to_owned()),
                buttons: vec![PromptButton::Other("OK".into())],
            },
            cx,
        );
    }

    fn notify(&self, cx: &mut App) {
        let _ = self.window.update(cx, |_, _, cx| cx.notify());
    }

    fn present(&self, id: Option<AlertRequestId>, spec: Spec, cx: &mut App) {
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
            match id {
                Some(id) => {
                    self.finish(id, CLOSED);
                }
                None => self.finish_about(cx),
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
            match id {
                Some(id) => {
                    controller.finish(id, result(answer, buttons, window_live));
                }
                None => cx.update(|cx| controller.finish_about(cx)),
            }
            cx.update(|cx| controller.notify(cx));
        });
        let mut state = self.state.borrow_mut();
        match id {
            Some(id) => {
                if let Some(pending) = state.pending.as_mut().filter(|pending| pending.id == id) {
                    pending.wait = Some(wait);
                }
            }
            None => state.about_wait = Some(wait),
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
    /// same way, and ends a native sheet still attached. A sheet is ended in a later
    /// main-thread task, outside every GPUI update and after GPUI's own deferred
    /// `beginSheet`, and `then` runs after it; with no sheet to end, `then` runs before
    /// this returns. Once the request is resolved, the native answer that ending the
    /// sheet produces is stale and delivers nothing. Calling it again only runs `then`.
    pub(crate) fn tear_down(&self, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
        let (pending, sheets, deferred, about_wait) = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            state.about = false;
            (
                state.pending.as_ref().map(|pending| pending.id),
                state.take_sheets(),
                state.deferred.take(),
                state.about_wait.take(),
            )
        };
        if let Some(id) = pending {
            self.finish(id, CLOSED);
        }
        self.close_pending_dialog();
        self.sheet_open.set(false);
        drop(about_wait);
        if let Some(request) = deferred {
            (self.completion)(request.id, CLOSED);
        }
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

    /// Ends this controller's work because its session is being replaced in the same
    /// window: nothing more is delivered for a pending, deferred or About alert, and
    /// later requests are refused. Returns the work that ends the native sheets still
    /// attached, for the next session's controller, and the completion of a panel
    /// request that was up, which the caller completes `window_closed` outside its
    /// update.
    pub(crate) fn retire(&self) -> Retired {
        let (sheets, pending, dialog, deferred, about_wait, closure) = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            state.about = false;
            (
                state.take_sheets(),
                state.pending.take(),
                state.dialog.take(),
                state.deferred.take(),
                state.about_wait.take(),
                state.closure.take(),
            )
        };
        self.sheet_open.set(false);
        drop((pending, deferred, about_wait, closure));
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

    /// Takes over the sheets a replaced session left attached and ends them in a later
    /// main-thread task, outside every GPUI update. A teardown that comes first ends them
    /// instead.
    pub(crate) fn end_inherited(&self, sheets: Vec<EndSheet>, cx: &App) {
        if sheets.is_empty() {
            return;
        }
        self.state.borrow_mut().inherited = sheets;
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

    fn window_closed(&self) {
        let (pending, deferred, about_wait) = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            state.about = false;
            (
                state.pending.as_ref().map(|pending| pending.id),
                state.deferred.take(),
                state.about_wait.take(),
            )
        };
        self.sheet_open.set(false);
        drop(about_wait);
        if let Some(request) = deferred {
            (self.completion)(request.id, CLOSED);
        }
        if let Some(id) = pending {
            self.finish(id, CLOSED);
        }
        self.close_pending_dialog();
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
