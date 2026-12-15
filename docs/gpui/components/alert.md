# Alert

`Alert` shows a native AppKit alert as a window-modal sheet on the app's main window
(a window the bundle opens beside it never carries one; [window](window.md#several-windows)),
through GPUI's `Window::prompt`, or as an `NSAlert` of Dekto's own when it has a
destructive or a preferred button ([Keys and the first focus](#keys-and-the-first-focus)).
[Dekto's own question](#dektos-own-alert) over an app that does not close is shown the second
way too. The JS facade is `packages/dekto/src/alert.ts`
(`Alert`), the command queue `dekto_gpui::transport` (`Handle::alert_blocking`,
`Command`), the per-window controller `dekto_gpui::prompt::Controller`, and quit and
close teardown `quit_routes::Exit`. The host-side token and reply slot are in
[host.md](../../host.md). The in-window `Sheet` is a different component
([sheet](sheet.md)).

## JS API

`Alert.alert(title, message?, buttons?, options?)` returns nothing. `Alert.show(...)`
returns a Promise of `{kind: "button", index}` or
`{kind: "dismissed", reason: "window_closed" | "native_cancelled"}`.

Omitted or empty `buttons` become one `OK` button; one to three are accepted. Each has
a non-empty `text`, an optional `style: "default" | "cancel" | "destructive"` (at most
one `cancel`), an optional `isPreferred` (on at most one button, of default style) and an
optional `onPress`. Order is kept: put a safe Return default first and Cancel last, and say
`destructive` for what cannot be undone. Any other field, such as React Native's
`cancelable`, is rejected. `options.level` is `info` (the default), `warning` or
`critical`; critical is a severity, not destructive styling. Call it from event
handlers or effects, with an acknowledged running session and exactly one startup
window. `alert` throws for invalid input and Busy, and `show` rejects with the same error;
no request queues behind an active alert.

A native close or cancellation calls only `options.onDismiss`; a chosen Cancel button
calls its own `onPress` instead. Callbacks stay in JS, are snapshotted at call time
and run with discrete React flushing. `show` runs the callback before it resolves, and
a callback that throws rejects the Promise. Asynchronous native failures reject with
an Error whose `code` is `submission` or `invalid_button`; for `alert`,
`options.onError` receives them, and without that callback they are logged once.
Callback failures follow the caught-error policy. A completion callback may open the
next alert.

## Ordering

An alert never overtakes an earlier commit. `Handle::alert_blocking` puts the request
on the same bounded FIFO as commits (`Command::Commit`, `Command::Alert`; clipboard and
Linking work share it, see [services](services.md#queueing)), so a commit submitted
before an alert is applied before the sheet is requested and one submitted after is
applied after. There is no second queue. An alert changes no node and no tree
revision, and emits no tree batch. Like `submit_blocking`, `alert_blocking` is for the
JS thread only. `close_submissions` wakes a blocked call, which gets its request back
and receives no completion. A failed session submits no alerts. A
[replaced session](window.md#session-replacement) receives no completion for a queued,
pending or deferred alert, and its native sheet ends.

Completion returns through `dekto_js::Handle::alert_result`; its reliable slot and its
lack of ordering against node events (no text sealing) are in [host.md](../../host.md).

## Presentation

`prompt::Controller` holds at most one pending alert per window and presents a
dequeued alert from an ordinary `WindowHandle::update`. Levels map one to one to GPUI's
`PromptLevel`. Buttons keep their order, as `prompt::PromptButton`s: GPUI's two kinds that
Dekto uses, `Other` and `Cancel`, and the two GPUI has not, `Preferred` and `Destructive`. A
second alert while one is pending, or one for a root other than the window's,
completes with `submission` and never reaches `Window::prompt`, which also avoids
GPUI's reentrant-prompt `unreachable!`.

Before presenting, the controller hides the tooltip as window deactivation does, ends a
held press without completing it ([Cancelled presses](#cancelled-presses)) and cancels
a reorder drag. In a menu-bar-only app whose main window is not on screen,
`Controller::present` first shows that window and activates the app
([status item](status-item.md#sheets-on-the-hidden-window)).

### Keys and the first focus

Escape answers only a `cancel`-style button, because the pinned backend binds Escape to that
button alone (`crates/gpui_macos/src/window.rs:1772`); an alert with no `cancel` button stays
open on Escape. Return answers the first button, unless that is the `cancel` one: AppKit
gives a button one key, Escape replaces Return, and then no key is bound to Return. The
backend also puts the keyboard focus, and so Space, on the last non-`cancel` button that is
not the first (`crates/gpui_macos/src/window.rs:1744`). When only the first button is not
`cancel`, AppKit puts it on Cancel.

GPUI's prompt can show neither a destructive nor a preferred button. On macOS an alert with
one of them is an `NSAlert` of Dekto's own ([HUE-1](../../decisions/HUE-1.md)):
`prompt::native` asks `prompt::alert::is_needed`, and every other alert stays on
`Window::prompt`. `prompt/alert.rs` holds the rules, apart from AppKit, and
`prompt/alert/macos.rs` builds the alert by them:

- **Return** answers the `Preferred` button, and without one the first button if it is an
  ordinary one. Never a destructive button: AppKit would take the key from it at layout
  anyway.
- **Escape** answers Cancel.
- **The focus** starts where GPUI's prompt puts it, unless that is a destructive button.
  Then it starts on Cancel, or else on the first button that is not destructive. An alert with
  only destructive buttons is left to AppKit, which starts on none of them, so only a click
  answers it.
- Any other button keeps the key AppKit gives its title, Command-D for "Don't Save".

| Buttons                                | Return  | Escape  | The focus starts on |
| -------------------------------------- | ------- | ------- | ------------------- |
| Delete, Cancel                         | Delete  | Cancel  | Cancel              |
| Delete (destructive), Cancel           | nothing | Cancel  | Cancel              |
| Cancel, Delete                         | nothing | Cancel  | Delete              |
| Cancel, Delete (destructive)           | nothing | Cancel  | Cancel              |
| Cancel, Delete (preferred)             | Delete  | Cancel  | Delete              |
| Save, Don't Save (destructive), Cancel | Save    | Cancel  | Cancel              |
| Delete (destructive)                   | nothing | nothing | nothing             |

The focus is the alert window's `initialFirstResponder`, set before the sheet begins and never
moved after that. The controller's wait for the answer begins the sheet, outside every GPUI
update; a window that closes first drops that wait, so no sheet begins on it. Off macOS, and
on GPUI's test window, these alerts go through `Window::prompt` too, where a destructive or
preferred button is an ordinary one.

### While it is up

While an alert, the About sheet or a file panel ([file dialog](file-dialog.md)) is up,
the shared `sheet_open` flag withdraws menu items
([menu bar](menu-bar.md#native-sheet-gate)) and AppKit owns the red close button
([sheet](sheet.md#close-button)). The three exclude each other: while a panel is up an
alert completes `submission` and About does nothing. [Dekto's own
alert](#dektos-own-alert) withdraws and refuses the same things while it is up, but takes
the place of a sheet that was there before it.
The alert controller is the session's, so while an alert is up Close Window is withdrawn
in every window of the session, not only the main one.

## Answers

Native answers, receiver cancellation and window closure all go through
`Controller::finish`. It accepts only the pending token and calls the completion
exactly once, with no controller borrow or surface lease held; late or duplicate
answers do nothing. Index `i < buttons` gives `{kind: "button", index: i}`; any other
index gives `invalid_button`. A cancelled answer receiver gives `native_cancelled`
while the window is live and `window_closed` once it is gone. The window-closed
observer that `Controller::install` registers resolves the pending alert
`window_closed` and drops the answer wait without waiting for AppKit; later alerts
resolve the same way without presenting. After the window is gone the command loop
keeps draining, so an alert queued behind a failed commit still resolves
`window_closed`.

## About sheet and a waiting alert

The app menu's About item presents the app name, "Built with Dekto" and OK through the
same controller (`Controller::about`), with no JS token and no completion, and only
when no alert is up. While About is up, one JS alert request waits behind it and
presents normally once About is answered; a further request is refused with
`submission`. Closing the window or quitting resolves the waiting request
`window_closed`, cancels the About wait and ends its sheet.

## Dekto's own alert

When an app that may ask before it closes does not let go, Dekto shows its own alert
([QUIT-2](../../decisions/QUIT-2.md)). The quit driver asks for it when the quit gate says
so ([window](window.md#asking-before-a-quit)), after it brought the main window forward.
`Controller::show_quit_alert` (`prompt/quit_alert.rs`) takes the alert's identity, the gate's
reason, the app's name and a report. JS has no part in it.

| Reason            | Title                           |
| ----------------- | ------------------------------- |
| `NotResponding`   | “App” is not responding.        |
| `NotFinished`     | “App” has not finished closing. |
| `AskedToStayOpen` | “App” asked to stay open.       |

The detail is "Changes you have not saved may be lost." and the level is `warning`. The
buttons are Cancel and Quit Anyway, in that order.

**No key quits by accident.** The alert can come up seconds after a Quit, while the person
is typing, and Space presses the focused button. So the keyboard focus starts on Cancel,
and Escape and Space answer Cancel. Return answers nothing. No key is bound to Quit Anyway:
the keyboard reaches it only after the person moves the focus there.

GPUI's prompt cannot do this: it puts the focus on Quit Anyway
([above](#keys-and-the-first-focus)), and with Quit Anyway first, Return would answer it. So
on macOS the alert is an `NSAlert` of Dekto's own, as an app's alert with a destructive button
is. `Spec::focus` asks for it: a spec with `Focus::Cancel` goes that way whatever its buttons
are, and starts on Cancel.

**What was up ends first.** The app's alert or panel resolves `window_closed`, the result
a quit gives, and so does an alert waiting behind About. `Controller::end_sheet_up` does
this alone, for a question the app is about to ask itself. Neither closes the controller:
the app can show an alert or a panel again later. The app's result is delivered before
the call returns. Dekto's alert is presented from a later task, after every sheet left to
end has ended, because ending a sheet ends whatever is attached then. So both calls may be
made inside an update of the window, as from its close button.

**The report runs exactly once**, with the alert's identity, in a main-thread task of its
own, so it may quit the app. A `Reporter` owes it: reporting consumes the reporter, and
dropping it reports `Ended`.

| What ended the alert                                                                                                                     | Outcome      |
| ---------------------------------------------------------------------------------------------------------------------------------------- | ------------ |
| Cancel or Escape                                                                                                                         | `Cancelled`  |
| Quit Anyway                                                                                                                              | `QuitAnyway` |
| The controller was already closed, the window could not show it, or the platform dropped its side without an answer                      | `NotShown`   |
| The window closed, the session was replaced, the app quit, `end_sheet_up`, another of Dekto's alerts, or a return code of neither button | `Ended`      |

A session that stops or fails keeps its window and its controller, so the quit driver, which
resets the gate then, also calls `Controller::end_quit_alert`: `end_sheet_up` if Dekto's
alert is the sheet that is up, and nothing otherwise.

## Window close and quit

AppKit does not terminate while a sheet is attached, even to a closed window. Every
quit the runner makes therefore goes through one helper, `quit_routes::Exit`: the
last-window close, the JS quit channel (`Handle::quit`), what the quit driver lets through
(the Quit menu item, the quit Apple Event, [window](window.md#asking-before-a-quit)) and
startup failures (before a window exists, where there is nothing to end). The runner never
removes its window itself.
`Exit::quit` runs `Controller::tear_down`, then asks the platform to quit:

1. It resolves the pending alert `window_closed`, the reason the window-closed path
   gives, so the result is the same whichever runs first. A waiting request resolves
   `window_closed` too, and later requests resolve that way without presenting.
2. It ends the sheet the controller presented, if still attached, with
   `endSheet:returnCode:` in a later main-thread task, outside every GPUI update,
   because AppKit may call GPUI's window callbacks from inside it. The task also comes
   after GPUI's own deferred `beginSheet`, so a quit right after a presentation still
   finds the sheet. The platform quit runs after it, or at once with no sheet to end.

The return code is `NSModalResponse::MAX` (`prompt::macos::TEARDOWN_RESPONSE`). Bare
`endSheet:` answers `NSModalResponseStop` (-1000), and the pinned backend's completion
runs `answer.try_into().unwrap()` (`crates/gpui_macos/src/window.rs:1791`), which
panics on a negative value. `MAX` converts and is larger than every button tag GPUI
assigns (`setTag(ix)`, `crates/gpui_macos/src/window.rs:1770`), so even if delivered it
would map to `invalid_button`. It is not delivered: the request is resolved before the
sheet ends, which drops the answer receiver, and the backend ignores the failed send.

The controller finds the `NSWindow` by identity at presentation, with no `unsafe`
(`appkit::native_window`), and holds it until the answer arrives or a teardown ends the
sheet, because GPUI closes the window on removal while the sheet stays attached.
GPUI's test window has no AppKit view; there the presenter prepares no sheet work and
teardown only resolves the request. `Exit::quit` has no veto and never waits on JS.

## Cancelled presses

A held press ends without completing when its release will go elsewhere: when the
controller presents a sheet and when the window becomes inactive.
`Renderer::cancel_press` (through `Surface::cancel_press`) clears the hit layer's press
marks, so no later release completes the press; clears the pressed chain of a pointer
or Space press, the held-button flag that suppresses tooltips, and the consumed-press
marker of a press made before a new modal's first frame; ends a TextInput drag, which
keeps its selection; and ends a slider drag as a release does: the drag posted
`slide_start`, so JS receives exactly one `slide_end` after the last `value_change`,
and a held-button move no longer drags.

No `press` is posted. The surface delivers the queued events after its entity lease,
as other surface events. A call with nothing held changes nothing and asks for no
frame, so the alert and deactivation paths may both run.

## Testing

GPUI's test platform keeps only button labels, so the level, cancel mapping,
cancellation and out-of-range indices are tested through the crate's presenter seam
(`prompt::Presenter`); title, detail, single invocation and label answers run against
the real `Window::prompt`. `packages/dekto/src/alert.test.ts` uses a native test double.
`prompt/alert/tests.rs` runs the key and focus rules over every kind of alert. The
`dekto-gpui-platform-status-menu` process builds Dekto's own alerts on the main thread, "Quit
Anyway" and an app's, never shown, and reads their keys and the button the focus starts on
from AppKit. Which button a key really presses is checked on screen.

## Invariants

- At most one alert is pending per window; GPUI's prompt is never invoked reentrantly.
- Every request completes exactly once, or is handed back by `close_submissions`.
- Dekto's own alert reports exactly one outcome, however it ends.
- On macOS no key answers Quit Anyway, and neither Return nor Space answers a destructive
  button, unless the person first moves the focus to it.
- No render, layout or paint path touches the controller; nothing waits on JS.
- No native answer can panic the pinned backend: teardown uses a non-negative return
  code and resolves the request first.

Stage IDs: AL-2, AL-2b, AL-3, AL-4, AL-4b, AL-5, MB-M0c, QUIT-1, QUIT-2, HUE-1
