# QUIT-2: The app may ask before it closes, and the person can always quit anyway

## Context

Every quit ends in `quit_routes::Exit`, which never waits on JS ([QUIT-1](QUIT-1.md)). So
an app with unsaved work has no moment to ask "Save changes?". Giving it one means
waiting for JS, and a bundle is untrusted: it may hang, never answer, or always refuse
(AGENTS.md invariant 6). A person must not need Force Quit because of any of that.

## Decision

- **The app's handler returns a decision.** `true` quits and anything else stays. JS can
  only answer a question native asked; it gains no way to quit the app by itself.
- **A process-owned gate sits in front of `Exit`.** `dekto_gpui::quit_gate::QuitGate` is
  a pure state machine: idle, asked, deciding, or Dekto's own alert up. The time is
  passed in and what to do comes back as a value. `Exit::quit` does not change and stays
  the one way out. `dekto_gpui::quit_driver::QuitDriver` is the gate's only caller: it puts
  every quit the person asks for to it and carries out what comes back
  ([window](../gpui/components/window.md#asking-before-a-quit)).
- **The rules.**
  1. With no handler mounted, a request quits at once.
  2. Otherwise the app is asked, and JS has 2 s to take the request.
  3. If JS has not taken it by then, native withdraws it, so JS never sees it, and
     Dekto's alert opens. If JS has taken it, the app may decide for as long as it likes.
  4. `true` quits. `false`, or a handler that throws, keeps the app open.
  5. Asking again while a request is open opens Dekto's alert. If JS had not taken the
     request yet, it is withdrawn at that moment, without waiting for the 2 s.
  6. After 2 refusals in 30 s, or 5 refusals at any distance, the next request opens
     Dekto's alert at once.
- **Dekto's alert offers Quit Anyway and Cancel, and never involves JS.** While it is up,
  further requests only bring it forward, and an answer from JS is ignored. It ends in
  exactly one of four ways: Quit Anyway and "could not be shown" quit; Cancel and "ended
  without a click" (its session was replaced or stopped) leave the gate idle. The
  refusals are cleared when it opens.
- **One press asks once.** A request less than 1 s after the one before it is the same
  press and does nothing, and it restarts that second. So a held Cmd-Q never skips the
  app's own question. It does not extend the 2 s either.
- **An open request outlives its handler.** An app may unmount its handler while it is
  still saving, so "nothing to ask" is read only when a new question would start.
- **Replacing, stopping or failing a session resets the gate**, the refusals and the last
  press included.
- **`QuitRequestId` names every question**, the app's and Dekto's. It belongs to the
  process and is never reused or reset, so a late timer, answer or alert outcome matches
  nothing.

| Constant              | Value | Meaning                                       |
| --------------------- | ----- | --------------------------------------------- |
| `QUIT_DELIVERY`       | 2 s   | how long JS has to take a request             |
| `QUIT_REPEAT`         | 1 s   | requests closer than this are one press       |
| `QUIT_REFUSALS`       | 2     | refusals in the window before Dekto's alert   |
| `QUIT_REFUSAL_WINDOW` | 30 s  | the time `QUIT_REFUSALS` are counted in       |
| `QUIT_REFUSALS_TOTAL` | 5     | refusals at any distance before Dekto's alert |

### The reply to the quit Apple Event

A log out, a restart and a shutdown ask through the quit Apple Event ([QUIT-1](QUIT-1.md)),
whose sender reads the reply. When the app may be asked, the handler suspends the event, and:

- if the app quits, by whatever route, the sender hears success before the platform is asked
  to quit;
- if the question ends and the app stays open, it hears `userCanceledErr` (-128), the code
  AppKit's own handler gives. That includes a session that ends with its question, and an
  event that only repeats a press the app has just refused;
- an event that joins an open question hears how that question ends;
- with nothing to ask, the event is not suspended: success at once, then the quit, to the
  letter as before. So is the 33rd sender while 32 wait (`MAX_WAITING`): other processes
  decide how many events there are.

## Why

**An alert at 2 s, not a quit.** A two-second pause does not prove a hang, and quitting
would lose the work this protects.

**A count that time does not clear.** The window alone leaves a trap. An app that always
refuses, asked every 16 s, never has two refusals in the last 30 s, so Dekto's alert
would never open, however often the person asked. A longer window only moves that limit.
With the total, a person who keeps asking is offered Quit Anyway by their 6th request
within one session, whatever the bundle does and however long the pauses are. With
pauses of at most 15 s it is the 3rd.

The cost falls on honest apps. Native cannot tell "the app refused" from "the person
chose Cancel in the app's own alert". So a person who cancels five times in one session,
even hours apart, gets Dekto's alert instead of the app's question on the sixth. Cancel
is the button Escape and Space answer, and after it the app is asked again.

**No key quits by accident.** The alert can appear while the person is typing. So the
keyboard focus starts on Cancel and no key is bound to Quit Anyway. GPUI's prompt puts the
focus on Quit Anyway, where one space would throw the person's work away, so on macOS Dekto
shows this alert itself ([alert](../gpui/components/alert.md#dektos-own-alert)).

**A reply that follows the decision.** Success at once would tell a log out that the app is
going while the person reads "Save changes?". With a handler, a hung app therefore holds a log out
on Dekto's alert until someone clicks, which it did not before; that was accepted on
2026-12-15, because the other choice is to lose the work. What loginwindow does with -128 is
not measured: it needs a real log out.

**Alert identities.** Resetting the gate while an alert is up, and opening another for
the next session, would otherwise let the first alert's late outcome idle the gate. The
click on the second alert would then do nothing.

## Consequences

- The caller must report each alert's end exactly once. An alert that ends silently
  leaves the gate waiting, and every later Quit would only bring the window forward.
- Taking a request and withdrawing it must share one lock, so a request is either
  delivered or withdrawn. The gate asks for the withdrawal through a closure, because
  its result decides the transition; the closure must not call the gate.
- The handler flag must not dip to "none" when a mounted handler is only replaced: a
  request that arrives in between would quit without asking. The engine therefore says
  "none" only once the JS task that took the handler away has ended, microtasks included.
- A bundle can reach the prelude's own functions: a stack trace names every function its
  handler was called through. So no function it can reach takes a request's name: the engine
  makes one native answer function per question, and only the prelude ever holds it.
- A session that is replaced takes its refusals with it, so the bound holds within one
  session. A bundle cannot use that to keep the person in: the runner applies a pending
  update at most once in a process
  ([ota](../ota.md#applying-the-pending-package-now)), its trial may fall back once, and
  a reload is the developer's act.
- "Could not be shown" quits also while a new session is held behind the last frame of the
  one before it, where no sheet can show. The person asked twice then, and the new session
  has drawn nothing they could lose.
- Units: ask-1 (this record, the gate and the identity), ask-2 (Dekto's alert), ask-3
  (quits go through the gate) and ask-4 (the host interface,
  [host.md](../host.md#quit-requests-host-interface-10)) are in, so a bundle can be asked
  through `__dekto.quitRequests`. ask-5 adds the package's hook, `useQuitRequest`
  ([host-apis.md](../host-apis.md#asking-before-the-app-quits)), which sets one listener for
  every mounted handler. ask-6 (the reply to the quit Apple Event that follows the
  decision) is in.
