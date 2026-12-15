//! Receives real quit Apple Events from other processes on the main thread, where `AppKit`
//! hands them over and no libtest test runs; `tests/platform_quit_event.rs` starts this
//! process once per case and reads its lines (QUIT-2).
//!
//! Each case is a real app with no window and no Dock icon (`dekto_gpui::quit_event_probe`)
//! that ends as its case says, through the platform's own quit. Its senders are processes of
//! this same binary. They share its output, and each prints what it heard as `sender:
//! <Heard>`; an event the app sends to itself prints `itself: <Heard>`.
//!
//! - `unhandled`: no handler, one event to itself, which quits.
//! - `refused`: the app refuses one sender, and quits once that has heard.
//! - `unreplied`: as `refused`, with a sender that wants no reply.
//! - `accepted`: the app agrees while one sender waits and an event of its own does; one more
//!   of its own, from another thread, does not wait.
//! - `bypassed`: the platform quits while a sender waits, with nothing decided.
//! - `send <process>` and `send-only <process>`: a sender, the second without a reply.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    let mut arguments = std::env::args().skip(1);
    let case = arguments.next();
    match (case.as_deref(), arguments.next()) {
        (Some("send"), Some(target)) => app::send(&target, true),
        (Some("send-only"), Some(target)) => app::send(&target, false),
        (Some(case), None) => app::run(case),
        _ => app::misused(),
    }
}

/// Only macOS has quit Apple Events; elsewhere there is nothing to check.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod app {
    use dekto_gpui::quit_event_probe::{Asked, Heard, run as run_app, send_quit};
    use gpui::{App, AsyncApp};
    use std::process::{Command, ExitCode};

    pub(super) fn misused() -> ExitCode {
        eprintln!("expected one case, or `send <process>`");
        ExitCode::FAILURE
    }

    /// Sends one quit event to `target` and prints what came back.
    pub(super) fn send(target: &str, wants_reply: bool) -> ExitCode {
        let Ok(target) = target.parse() else {
            return misused();
        };
        let heard = send_quit(Some(target), wants_reply);
        println!("sender: {heard:?}");
        match heard {
            Heard::Failed(_) => ExitCode::FAILURE,
            Heard::Success | Heard::Refused(_) | Heard::Nothing => ExitCode::SUCCESS,
        }
    }

    /// Runs `case`. The process ends inside it, unless it never started.
    pub(super) fn run(case: &str) -> ExitCode {
        let started = match case {
            "unhandled" => run_app(false, |_, cx| {
                cx.spawn(async |_| send_to_itself()).detach();
            }),
            "refused" => run_app(true, |asked, cx| on_ask("send", asked, cx, refused)),
            "unreplied" => run_app(true, |asked, cx| on_ask("send-only", asked, cx, refused)),
            "accepted" => run_app(true, |asked, cx| on_ask("send", asked, cx, accepted)),
            "bypassed" => run_app(true, |asked, cx| on_ask("send", asked, cx, bypassed)),
            _ => return misused(),
        };
        if let Err(error) = started {
            eprintln!("the app did not start: {error}");
        }
        ExitCode::FAILURE
    }

    fn send_to_itself() {
        println!("itself: {:?}", send_quit(None, true));
    }

    /// A sender's process: a message once it heard something.
    type SenderEnded = async_channel::Receiver<()>;

    /// Starts a sender in its `mode` and goes on with `then` when its event has asked the
    /// app.
    fn on_ask<Then: Future<Output = ()> + 'static>(
        mode: &'static str,
        asked: Asked,
        cx: &App,
        then: impl FnOnce(Asked, dekto_core::QuitRequestId, SenderEnded, AsyncApp) -> Then + 'static,
    ) {
        cx.spawn(async move |cx| {
            let sender = start_sender(mode);
            if let Some(request) = asked.next().await {
                then(asked, request, sender, cx.clone()).await;
            }
        })
        .detach();
    }

    async fn refused(
        asked: Asked,
        request: dekto_core::QuitRequestId,
        sender: SenderEnded,
        cx: AsyncApp,
    ) {
        asked.answer(request, false);
        // The app still runs, or nobody would be here to hear it.
        if sender.recv().await.is_ok() {
            cx.update(|cx| cx.quit());
        }
    }

    async fn accepted(
        asked: Asked,
        request: dekto_core::QuitRequestId,
        _sender: SenderEnded,
        _cx: AsyncApp,
    ) {
        send_to_itself();
        if std::thread::spawn(send_to_itself).join().is_err() {
            eprintln!("the sending thread panicked");
        }
        asked.answer(request, true);
    }

    async fn bypassed(
        _asked: Asked,
        _request: dekto_core::QuitRequestId,
        _sender: SenderEnded,
        cx: AsyncApp,
    ) {
        cx.update(|cx| cx.quit());
    }

    /// Starts a process that sends this one a quit event. If its send fails there is nothing
    /// to wait for, so this process ends with a failure then.
    fn start_sender(mode: &'static str) -> SenderEnded {
        let (ended, sender) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let sent = std::env::current_exe().and_then(|binary| {
                Command::new(binary)
                    .args([mode, &std::process::id().to_string()])
                    .status()
            });
            match sent {
                Ok(status) if status.success() => {
                    // The case may be over without it.
                    let _ = ended.send_blocking(());
                }
                failed => {
                    eprintln!("the sender failed: {failed:?}");
                    std::process::exit(1);
                }
            }
        });
        sender
    }
}
