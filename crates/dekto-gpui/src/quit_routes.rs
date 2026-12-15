//! The way out of the app and what leads to it: [`Exit`], and the routes by which the main
//! window's end, the runner and the platform reach it.

use crate::quit_replies::QuitReplies;
use crate::session::{RunResult, Submissions};
use std::rc::Rc;

/// The one way the runner quits. `AppKit` will not terminate while an alert sheet is
/// attached, so a quit first tears down the window's alert controller, once one is
/// attached, and asks the platform to quit only after that.
#[derive(Clone)]
pub(crate) struct Exit {
    alerts: Rc<std::cell::RefCell<Option<crate::prompt::Controller>>>,
    /// The platform quit: `App::quit` in production, a recorder in tests, because the
    /// test platform's quit does nothing.
    platform: Rc<dyn Fn(&mut gpui::App)>,
    /// Who waits to hear whether the app quits.
    replies: QuitReplies,
}

impl Exit {
    /// An exit with no alert controller yet, quitting through `platform`.
    pub(crate) fn new(platform: Rc<dyn Fn(&mut gpui::App)>) -> Self {
        Self {
            alerts: Rc::default(),
            platform,
            replies: QuitReplies::default(),
        }
    }

    /// The platform's senders that wait to hear whether the app quits.
    pub(crate) fn replies(&self) -> &QuitReplies {
        &self.replies
    }

    /// Makes every later quit tear down `alerts` first, in place of the controller of
    /// the session it replaces.
    pub(crate) fn attach(&self, alerts: crate::prompt::Controller) {
        let replaced = self.alerts.borrow_mut().replace(alerts);
        debug_assert!(
            replaced.is_none_or(|replaced| replaced.closed()),
            "the runner has one window and one running session"
        );
    }

    /// Tells whoever waits that the app quits, resolves a pending alert and ends its native
    /// sheet, then asks the platform to quit. Never waits on JS.
    pub(crate) fn quit(&self, cx: &mut gpui::App) {
        // First: ending Dekto's alert leaves no question open, which says "stays open".
        self.replies.quit();
        let alerts = self.alerts.borrow().clone();
        let platform = self.platform.clone();
        match alerts {
            Some(alerts) => alerts.tear_down(cx, move |cx| platform(cx)),
            None => platform(cx),
        }
    }
}

/// Quits through `exit` once the main window `main` closes. A window the session opened
/// beside it closes without quitting (mw-6a), so the main window is always the last.
pub(crate) fn close_on_window_exit(
    cx: &mut gpui::App,
    main: gpui::WindowId,
    submissions: Submissions,
    exit: Exit,
) {
    cx.on_window_closed(move |cx, closed| {
        if closed == main {
            submissions.end();
            exit.quit(cx);
        }
    })
    .detach();
}

pub(crate) fn receive_quit(
    cx: &gpui::App,
    quit: async_channel::Receiver<()>,
    submissions: Submissions,
    exit: Exit,
) -> gpui::Task<()> {
    cx.spawn(async move |cx| {
        if quit.recv().await.is_ok() {
            submissions.end();
            cx.update(|cx| exit.quit(cx));
        }
    })
}

/// Puts `AppKit`'s quit Apple Event through `quits`, and has a quit that goes round
/// `exit` answer the events that wait. Runs inside `applicationDidFinishLaunching:`, after
/// `AppKit` registered its own handler for the event, so this one replaces it. Call it
/// before [`install_shutdown`] ([`answer_at_app_quit`]).
#[cfg(target_os = "macos")]
pub(crate) fn install_system_quit(
    cx: &gpui::App,
    exit: &Exit,
    quits: crate::quit_driver::QuitDriver,
) {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        unreachable!("GPUI runs the app's callbacks on the main thread")
    };
    answer_at_app_quit(cx, exit);
    let (requests, arrived) = SystemQuits::new(quits.clone());
    let hook = crate::quit_event::install(requests, mtm);
    receive_system_quit(cx, arrived, quits, hook);
}

/// Answers whoever waits when the platform ends the app without [`Exit`], which answers
/// them otherwise. GPUI runs quit observers in the order they were added, so this goes
/// before [`install_shutdown`], whose hook may end the process.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn answer_at_app_quit(cx: &gpui::App, exit: &Exit) {
    let replies = exit.replies().clone();
    cx.on_app_quit(move |_| {
        replies.quit();
        async {}
    })
    .detach();
}

/// Where the platform's quit event handler puts each event.
#[cfg(any(target_os = "macos", test))]
pub(crate) struct SystemQuits {
    requests: async_channel::Sender<()>,
    quits: crate::quit_driver::QuitDriver,
}

#[cfg(any(target_os = "macos", test))]
impl SystemQuits {
    /// A destination, and the requests it makes of `quits`, for [`receive_system_quit`].
    pub(crate) fn new(
        quits: crate::quit_driver::QuitDriver,
    ) -> (Self, async_channel::Receiver<()>) {
        let (requests, arrived) = async_channel::bounded(1);
        (Self { requests, quits }, arrived)
    }

    /// One event arrived. Call it inside the event's handler, on the main thread; it only
    /// posts a request and touches no app state of GPUI's. When the app may be asked first,
    /// it has the sender wait through `suspend`. Otherwise it leaves the event alone, and
    /// the sender gets the handler's empty reply, which means success, as it returns.
    pub(crate) fn request(&self, suspend: impl FnOnce() -> Option<crate::quit_replies::Waiting>) {
        self.quits.hold_sender(suspend);
        self.post();
    }

    /// The request alone, for an event whose sender cannot wait. It touches nothing but the
    /// channel, so it may be called on any thread.
    pub(crate) fn post(&self) {
        // A request already on its way takes the senders that arrived since along. The route
        // keeps the channel open for as long as the handler is registered.
        let _ = self.requests.try_send(());
    }
}

/// Routes quits the platform starts on its own (`AppKit`'s quit Apple Event: a
/// scripted quit and logout's reason-tagged quit, and Dock Quit as expected but not
/// measured) into `quits`, as the person's own requests. Once the person's request quit,
/// later ones change nothing while the platform quits. `hook` is what posts the requests;
/// the route owns it for as long as the app runs, so a later request still finds a live
/// handler. Never waits on JS. Only macOS has a platform quit event; tests drive the
/// route on every platform.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn receive_system_quit<Hook: 'static>(
    cx: &gpui::App,
    requests: async_channel::Receiver<()>,
    quits: crate::quit_driver::QuitDriver,
    hook: Hook,
) {
    cx.spawn(async move |cx| {
        let _hook = hook;
        while requests.recv().await.is_ok() {
            cx.update(|cx| quits.system_request(cx));
        }
    })
    .detach();
}

pub(crate) fn install_shutdown(
    cx: &gpui::App,
    submissions: Submissions,
    result: RunResult,
    shutdown: crate::Shutdown,
) {
    let mut shutdown = Some(shutdown);
    cx.on_app_quit(move |cx| {
        // Before the hook, which may end the process (ntf-6).
        crate::notifications::at_quit(cx);
        submissions.end();
        let callback = shutdown.take();
        let outcome = result.replace(Ok(()));
        // Synchronous teardown precedes GPUI's bounded wait for quit futures.
        // GPUI removes quit observers before invocation, so this is one-shot.
        if let Some(callback) = callback {
            callback(outcome);
        }
        async {}
    })
    .detach();
}
