//! What the sender of a real quit Apple Event hears, across processes (QUIT-2): nothing
//! until the app decided, then success if it quits and `userCanceledErr` (-128) if it stays
//! open. With no handler to ask, success before anything else happens.
//!
//! `AppKit` hands other processes' events over on the main thread, and libtest runs every
//! test on another, so `dekto-gpui-platform-quit-event` is the app, once per case, and its
//! own sender. An app may hear events from itself too, but those never get a late reply.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
#![cfg(target_os = "macos")]

use std::process::Command;

/// Runs `case` and returns what was heard, sorted. Every case ends in a clean quit.
fn heard(case: &str) -> Vec<String> {
    // Returns once the senders, which hold the same output, have ended too.
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-gpui-platform-quit-event"))
        .arg(case)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{case}: {stdout}\n{stderr}");
    let mut heard: Vec<String> = stdout.lines().map(str::to_owned).collect();
    heard.sort();
    heard
}

#[test]
fn without_a_handler_the_event_is_answered_before_its_handler_returns() {
    // An event to oneself gets a reply only then.
    assert_eq!(heard("unhandled"), ["itself: Success"]);
}

#[test]
fn a_sender_hears_user_canceled_when_the_app_stays_open() {
    assert_eq!(heard("refused"), ["sender: Refused(-128)"]);
}

#[test]
fn a_sender_that_wants_no_reply_is_refused_without_one() {
    // The app lives on after it resumed the event, and quits by itself. That it leaves the
    // missing reply alone, as the header asks, cannot be seen: macOS ignores a write to it.
    assert_eq!(heard("unreplied"), ["sender: Nothing"]);
}

#[test]
fn a_sender_hears_success_when_the_app_quits() {
    // -1712, errAETimeout, is how the second event, the app's own, says it waits too. The
    // third comes from a thread that may not touch what the answer needs, and is answered at
    // once.
    assert_eq!(
        heard("accepted"),
        [
            "itself: Failed(-1712)",
            "itself: Success",
            "sender: Success"
        ]
    );
}

#[test]
fn a_sender_hears_success_when_the_platform_quits_without_a_decision() {
    // Not `Nothing`, which an event still suspended at the end would give.
    assert_eq!(heard("bypassed"), ["sender: Success"]);
}
