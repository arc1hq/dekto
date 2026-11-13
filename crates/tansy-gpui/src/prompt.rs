//! Native alert presentation for one window.
//!
//! The controller holds at most one pending alert. It asks GPUI for a prompt from an
//! ordinary main-thread update, never from render, layout or paint, and it delivers
//! exactly one completion per request it is handed. Native answers, receiver
//! cancellation and window closure all race through [`Controller::finish`], which
//! accepts only the pending token, so a late or duplicate answer is a no-op.

use crate::application::Surface;
use gpui::{App, PromptButton, PromptLevel, Window, WindowHandle};
use std::{cell::RefCell, future::Future, pin::Pin, rc::Rc};
use tansy_core::{
    AlertButtonStyle, AlertDismissReason, AlertLevel, AlertRequest, AlertRequestId, AlertResult,
    AlertServiceError, NodeId,
};

/// Receives one completion; called with no controller borrow or entity lease held.
pub(crate) type Completion = Rc<dyn Fn(AlertRequestId, Result<AlertResult, AlertServiceError>)>;

/// The platform's eventual answer: a button index, or `None` when its sender dropped.
pub(crate) type Answer = Pin<Box<dyn Future<Output = Option<usize>>>>;

/// Requests one native prompt. Production uses [`native`]; tests substitute a seam that
/// can cancel or answer out of range, which GPUI's test platform cannot.
pub(crate) type Presenter = Rc<dyn Fn(Spec, &mut Window, &mut App) -> Answer>;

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
        Box::pin(async move { receiver.await.ok() })
    })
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

struct State {
    pending: Option<Pending>,
    /// Set once by the window-closed observer; later requests resolve `window_closed`.
    closed: bool,
}

/// Alert controller for one window. Cloning shares the same state.
#[derive(Clone)]
pub(crate) struct Controller {
    window: WindowHandle<Surface>,
    root: NodeId,
    presenter: Presenter,
    completion: Completion,
    state: Rc<RefCell<State>>,
    #[cfg(test)]
    pub(crate) invocations: Rc<std::cell::Cell<usize>>,
}

impl Controller {
    /// A controller for `window`, whose registered native root is `root`. Observes the
    /// window's closure so a pending alert resolves `window_closed` without waiting for
    /// the platform.
    pub(crate) fn install(
        cx: &App,
        window: WindowHandle<Surface>,
        root: NodeId,
        presenter: Presenter,
        completion: Completion,
    ) -> Self {
        let controller = Self {
            window,
            root,
            presenter,
            completion,
            state: Rc::new(RefCell::new(State {
                pending: None,
                closed: false,
            })),
            #[cfg(test)]
            invocations: Rc::default(),
        };
        let observer = controller.clone();
        let id = window.window_id();
        cx.on_window_closed(move |_, closed| {
            if closed == id {
                observer.window_closed();
            }
        })
        .detach();
        controller
    }

    /// Presents `request`, or completes it at once when it cannot be presented: the
    /// window has closed (`window_closed`), it names another root, or another alert is
    /// still pending (`submission`). Never invokes a second prompt while one is pending.
    pub(crate) fn open(&self, request: AlertRequest, cx: &mut App) {
        let (id, root, spec) = split(request);
        let refusal = {
            let mut state = self.state.borrow_mut();
            if state.closed {
                Some(CLOSED)
            } else if root != self.root || state.pending.is_some() {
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
        let buttons = spec.buttons.len();
        let presenter = self.presenter.clone();
        #[cfg(test)]
        let invocations = self.invocations.clone();
        let answer = self.window.update(cx, |surface, window, cx| {
            // The sheet takes the window's input, as deactivation does: dismiss a shown
            // or pending tooltip and end a held press through the same paths.
            surface.renderer.hide_tooltip(false);
            surface.cancel_press(cx);
            surface.arm_tooltip_timer(cx);
            cx.notify();
            #[cfg(test)]
            invocations.set(invocations.get() + 1);
            presenter(spec, window, cx)
        });
        let Ok(answer) = answer else {
            self.finish(id, CLOSED);
            return;
        };
        let controller = self.clone();
        let wait = cx.spawn(async move |cx| {
            let answer = answer.await;
            let window_live = cx.update(|cx| controller.window.update(cx, |_, _, _| ()).is_ok());
            controller.finish(id, result(answer, buttons, window_live));
        });
        if let Some(pending) = self
            .state
            .borrow_mut()
            .pending
            .as_mut()
            .filter(|pending| pending.id == id)
        {
            pending.wait = Some(wait);
        }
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
        (self.completion)(id, result);
        // Dropped after delivery; when this runs inside the wait itself, GPUI drops the
        // future after the current poll.
        drop(pending.wait);
        true
    }

    fn window_closed(&self) {
        let pending = {
            let mut state = self.state.borrow_mut();
            state.closed = true;
            state.pending.as_ref().map(|pending| pending.id)
        };
        if let Some(id) = pending {
            self.finish(id, CLOSED);
        }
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
