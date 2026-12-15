//! The way out of the app and what leads to it: [`Exit`], and the routes by which the main
//! window's end, the runner and the platform reach it.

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
}

impl Exit {
    /// An exit with no alert controller yet, quitting through `platform`.
    pub(crate) fn new(platform: Rc<dyn Fn(&mut gpui::App)>) -> Self {
        Self {
            alerts: Rc::default(),
            platform,
        }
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

    /// Resolves a pending alert and ends its native sheet, then asks the platform to
    /// quit. Never waits on JS.
    pub(crate) fn quit(&self, cx: &mut gpui::App) {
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

/// Puts `AppKit`'s quit Apple Event through `quits`. Runs inside
/// `applicationDidFinishLaunching:`, after `AppKit` registered its own handler for the
/// event, so this one replaces it.
#[cfg(target_os = "macos")]
pub(crate) fn install_system_quit(cx: &gpui::App, quits: crate::quit_driver::QuitDriver) {
    let (quit_events, quit_requests) = async_channel::bounded(1);
    let hook = crate::quit_event::install(quit_events);
    receive_system_quit(cx, quit_requests, quits, hook);
}

/// Routes quits the platform starts on its own (`AppKit`'s quit Apple Event: a
/// scripted quit and logout's reason-tagged quit, and Dock Quit as expected but not
/// measured) into `quits`, as the person's own requests. Once one of them quit, later
/// ones change nothing while the platform quits. `hook` is what posts the requests; the
/// route owns it for as long as the app runs, so a later request still finds a live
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
        let mut quitting = false;
        while requests.recv().await.is_ok() {
            if !quitting {
                quitting = cx.update(|cx| {
                    quits.request(cx);
                    quits.quitting()
                });
            }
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
