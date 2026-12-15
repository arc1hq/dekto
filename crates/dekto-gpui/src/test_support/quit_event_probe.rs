//! A real app that opens no window and shows nothing, whose quit Apple Events go through the
//! production route, with the caller as the app's JS (QUIT-2). `AppKit` hands events from
//! other processes over on the main thread only, where no libtest test runs, so
//! `dekto-gpui-platform-quit-event` uses this from its own `main`.

use crate::application::{Exit, Surface, install_system_quit};
use crate::quit_driver::QuitDriver;
pub use crate::quit_event::sending::Heard;
use crate::quit_lane::{AppEnd, QuitQuestions, lane};
use dekto_core::QuitRequestId;
use gpui::{App, WindowHandle, WindowId};
use std::rc::Rc;

/// The app's side of the quit question.
pub struct Asked {
    app: AppEnd,
    requests: async_channel::Receiver<QuitRequestId>,
}

impl Asked {
    /// Waits until native asks the app whether it may quit; `None` if its session ended
    /// first.
    pub async fn next(&self) -> Option<QuitRequestId> {
        self.requests.recv().await.ok()
    }

    /// The app's answer to `request`.
    pub fn answer(&self, request: QuitRequestId, quit: bool) {
        self.app.answer(request, quit);
    }
}

/// Runs the app until something quits it, which ends the process successfully. It has a
/// handler to ask if `handler` says so, and `started` runs once it serves quit events.
///
/// # Errors
/// Never: the app's one node has an identity in range.
pub fn run(
    handler: bool,
    started: impl FnOnce(Asked, &mut App) + 'static,
) -> Result<(), dekto_core::ValueError> {
    let root = dekto_core::NodeId::new(0)?;
    // GPUI's name for the Accessory policy: no Dock icon, and nothing takes the focus.
    let application = gpui_platform::application().with_windowing(gpui::WindowingRequest::Headless);
    application.run(move |cx| {
        let exit = Exit::new(Rc::new(|cx: &mut App| cx.quit()));
        let quits = QuitDriver::new(exit.clone(), "Probe");
        install_system_quit(cx, &exit, quits.clone());
        let (app, native) = lane();
        app.set_handler(handler);
        let (ask, requests) = async_channel::unbounded();
        // No such window exists. The driver only brings it forward and shows Dekto's alert on
        // it, and both pass over a window that is gone.
        let window = WindowHandle::<Surface>::new(WindowId::from(u64::MAX));
        let alerts = crate::prompt::Controller::install(
            cx,
            window,
            root,
            crate::prompt::native(),
            Rc::new(|_, _| {}),
        );
        let questions = QuitQuestions {
            ask: Box::new(move |request| {
                // The caller may have heard all it wants to.
                let _ = ask.try_send(request);
            }),
            take_back: Box::new(|_| false),
        };
        quits.start_session(window.into(), alerts, questions, native, cx);
        started(Asked { app, requests }, cx);
    });
    Ok(())
}

/// Sends a quit event to the process `target`, or to this one, and returns what its sender
/// heard, which is [`Heard::Nothing`] at once unless it `wants_reply`. It never asks the person for consent; call it on the main thread.
#[must_use]
pub fn send_quit(target: Option<i32>, wants_reply: bool) -> Heard {
    crate::quit_event::sending::quit(target, wants_reply)
}
