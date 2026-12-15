# QUIT-1: Replace AppKit's quit Apple Event handler

## Context

Every quit Dekto starts goes through `quit_routes::Exit`, which resolves a pending
alert and ends its sheet before the platform quits. Quits that AppKit starts itself
(a scripted quit, logout, restart, shutdown, and Dock Quit as expected) arrive as the
quit Apple Event. AppKit's default handler checks the attached sheet first: with a
two-or-more-button alert it replies `userCanceledErr` (-128) and the app keeps running;
with a one-button alert it presses that button. Neither `terminate:` nor
`applicationShouldTerminate:` runs in the first case, so a delegate method could not
help (GPUI's delegate has none, `crates/gpui_macos/src/platform.rs:75-160`).
Registering a handler needs Objective-C calls with no safe binding in the locked
dependencies.

## Decision

`dekto_gpui::quit_event` registers its own handler for `kCoreEventClass` /
`kAEQuitApplication` in the run callback, after AppKit's, replacing it. The handler
only posts on a one-slot channel and replies success; `quit_routes::receive_system_quit`
puts the request to the quit driver, which quits once, after asking the app if it has a
handler ([QUIT-2](QUIT-2.md)). By the user's decision (2026-11-18), `quit_event.rs` may use
`unsafe`, with a `// SAFETY:` proof on each site.

Since ask-6 the handler also suspends the event when the app may be asked first, and its
reply follows the decision: success if the app quits, -128 if it stays open
([QUIT-2](QUIT-2.md#the-reply-to-the-quit-apple-event)). An app with no handler keeps the
reply above: success at once, then the quit.

## Why

With the old handler a two-button alert answered -128 and the app was still running 5 s
later. With the replacement, every measured case (two buttons, one button, a
`kAEReallyLogOut` reason, JS in an endless loop, two events at once) replied success
and exited 0; the one-button case delivered `window_closed`.

## Consequences

- The handler must never block or call GPUI or JS; it only `try_send`s and, since ask-6,
  reads whether the app may be asked and suspends the event.
- Every suspended event must be resumed exactly once, on every way out of the question and
  of the app ([window](../gpui/components/window.md#what-the-sender-hears)).
- `App::quit` must keep sending `terminate:` without posting a quit event, so the exit
  never re-enters the handler.
- The hook lives for the app's life; its `Drop` removes the registration first.
- A later GPUI that registers its own handler after the run callback would silently
  replace Dekto's.
- Dropped from AppKit's handler: consulting `NSDocumentController`, passing the reason.
- `dekto-js`'s `tests::unsafe_scope` allow-list names `quit_event.rs`.
- Rule: [window](../gpui/components/window.md#quit).
