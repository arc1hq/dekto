# NTF-1: System notifications go through Dekto's own adapter, only inside a `.app`, from first use

## Context

Apps want to post macOS notifications, ask for permission and hear clicks. macOS serves
them through `UNUserNotificationCenter`, which needs the process to belong to an app
bundle. The pinned GPUI already wraps a little of it (`show_system_notification`,
`dismiss_system_notification`, `on_system_notification_response`), with no permission
read, no permission request with a result, no subtitle, sound or data, and no post
result; its first show prompts on its own.

A probe before this stage asked a scratch binary for the centre and its settings, in
several layouts, on macOS 27.2.1 (arm64). No run requested authorisation or posted
anything.

| Run         | Layout                                                                 | Result                                                                                                                                                  |
| ----------- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| a, a2       | bare executable, no Info.plist, no bundle identifier                   | SIGABRT: `NSInternalInconsistencyException: bundleProxyForCurrentProcess is nil`, raised inside `dispatch_once`; the `@catch` around the call never ran |
| c (control) | bare executable; the shim raises an ordinary `NSException`             | caught: the shim does catch ordinary exceptions                                                                                                         |
| b, b2       | `.app` with an Info.plist identifier, ad hoc signed                    | both calls return; status 0 (not determined); the settings callback ran on a background thread                                                          |
| c2          | the same `.app`, not re-signed (linker signature only)                 | as b                                                                                                                                                    |
| e           | bare executable with an Info.plist embedded in `__TEXT,__info_plist`   | SIGABRT as in a, although it has a bundle identifier                                                                                                    |
| f           | `.app` whose executable is a symlink to another `.app`'s executable    | passes; the main bundle is the link's `.app`                                                                                                            |
| g           | `.app` whose executable is a symlink to a bare copy outside any bundle | passes; the main bundle is the link's `.app`                                                                                                            |

What follows: the abort cannot be caught in process (not by `@try`, objc2's exception
catching or `catch_unwind`), and `dispatch_once` makes the first touch decide for the
whole process. A bundle identifier alone, GPUI's guard, lets run e through.

## Decision

- **The eligibility guard.** Dekto touches `UNUserNotificationCenter` only when the main
  bundle has a non-empty identifier **and** its path ends in `.app` (case-insensitive).
  Every passing run had both; every abort lacked the `.app` path. The guard reads the
  process layout, which a bundle cannot change. Otherwise every call answers
  `unavailable` and nothing aborts. So a bare runner (`dekto-runner bundle.js`,
  `pnpm gallery`, a test, `dekto dev` without its wrapper) is `unavailable`, and a packaged
  app, ad hoc or Developer ID, can notify.
- **First use, never at launch.** The centre is taken and the delegate set on the first
  notification call of any session, including `listen`, which the facade sends when the
  first click listener is added. The outcome, installed or `unavailable`, holds for the
  process and is never retried.
- **Dekto's own adapter, never GPUI's notification functions.** dekto-gpui talks to the
  centre with `objc2-user-notifications` behind a test seam and never calls
  `show_system_notification`, `dismiss_system_notification` or
  `on_system_notification_response`: the centre has one weak delegate slot, and GPUI
  takes it the first time any of them runs, after which clicks no longer reach Dekto. A
  GPUI upgrade that starts calling them itself breaks clicks, so the unit that adds the
  adapter puts the rule in the pin-upgrade checklist.
- **Bespoke host members.** JS reaches the service through `notifications(request)` and
  `listenNotifications(listener)` on the host object, not a shared service mechanism.
  The batch's one host-interface bump, 8 → 9, covers them. The wire protocol does not
  change.
- **Types, limits and rates in dekto-core** (`host_api/notification.rs`):
  - `NotificationCommand` (`listen`, `get_permission`, `request_permission`, or `post`
    with a `NotificationRequest`), `NotificationResult`, `NotificationResponse` (a click,
    bounded before JS sees it) and `NotificationPermission` (`granted`, `denied`,
    `undetermined`, `unavailable`).
  - Caps in UTF-8 bytes: title 1,024 (not empty), subtitle 1,024, body 4,096, id 256 (not
    empty), data 4,096. A caller holding UTF-16 refuses more code units than the cap
    before converting. NUL is refused everywhere; C0 controls (U+0001 to U+001F) are
    refused in the title, subtitle and id, and in the body except line feed and tab;
    data takes any other text. DEL and C1 controls pass everywhere, and an empty
    subtitle, body or data is accepted. Lone surrogates are the engine's to refuse.
  - At most 8 calls in flight per session (`busy` past that), and at most 16 clicks
    queued for JS (a later one is dropped).
  - Process-wide buckets, taken when the call executes: posts a burst of 10, then one
    every 3 s; permission reads and requests 10 a second with a burst of 2; `listen`
    takes none. A reload or an update apply does not refill them.
  - `UNAuthorizationStatus` maps 0 to undetermined, 1 to denied, and 2 (authorized),
    3 (provisional) and 4 (ephemeral) to granted. Any other value is denied, so an
    unknown state never lets a post through.
- **Errors.** Two new `HostApiError` codes: `not_allowed` (a post while permission is
  not granted, or the system's own refusal of this app) and `notification_failed` (the
  system refused an allowed call for another reason). Every other refusal reuses an
  existing code.
- **Defaults chosen for this stage.**
  - `HostApiPolicy::notifications` defaults to true: the person's consent prompt is the
    real gate.
  - A post never prompts. Without permission it rejects `not_allowed`; the app calls
    `requestPermission` when it chooses.
  - A notification carries an id and a data string. Data lives in the notification's
    user info, so a click after a reload, an update or a relaunch still carries it.
  - A click changes no window: macOS activates the app, and JS decides what to show, in
    a menu-bar-only app too.
  - Not in this version: the click that launched the app, dismissing or clearing,
    action buttons and replies, attachments, scheduling, badges, alert style and push.
- **`dekto dev` gets a wrapper `.app`.** A later unit stages `<Name> Dev.app` with
  identifier `<app id>.dev` and an executable that is a symlink to the runner (probe runs
  f and g), and starts the runner through it. Without `"dekto".app` there is no wrapper
  and dev answers `unavailable`. At the end of a dev run the runner removes all of this
  app's delivered notifications (`removeAllDeliveredNotifications`), if this run
  installed the centre. Ad hoc signing of the
  wrapper is added only if macOS refuses authorisation to an unsigned bundle.

## Why

The abort is a process crash that no code can catch, so the guard is the only defence,
and invariant 6 (input from JS never crashes the runner) rests on it. It is inferred
from eight runs on one macOS version. Taking the centre at first use limits a gap in it
to apps that use notifications, at the moment they do; at launch, with the policy on by
default, the same gap would crash every packaged Dekto app. The cost is that a click on
a notification from an earlier launch, made before this launch's JS has used the API or
added a listener, is lost. An app that cares adds its listener in its root component.

GPUI's API lacks what apps need (a permission read and request, subtitle, sound, data, a
post result), prompts as a side effect of the first post, and has the weaker guard. An
adapter of a few hundred lines on the same objc2 crate costs less than working around it.

Process-wide buckets, taken at execution, mean a hostile over-the-air bundle cannot
reset its spam budget by reloading, and a refusal reaches JS as the call's rejection
like every other service failure. Everything a bundle can do here, the app's first
bundle could do under the same consent: it cannot grant itself anything.

## Consequences

- Units: ntf-1 (this record and the dekto-core types), ntf-2a (dekto-gpui execution
  behind the seam), ntf-2b (the objc2 adapter and the guard), ntf-3 (the engine members
  and host 9), ntf-4 (the runner, and the bare-runner process test that proves the guard
  keeps the abort unreachable), ntf-5 (the TypeScript facade), ntf-6 (the dev wrapper),
  ntf-7 (docs), ntf-8 (the gallery card).
- No test may run inside a `.app`: only the guard keeps the test suites away from the
  notification daemon.
- `notification_failed` carries no detail: `HostApiError` is a fieldless code, and the
  adapter's `OsError` (domain and code) is used only to tell `not_allowed` apart.
  `notification_failed` also answers a call whose reply native lost.
- Residual risk: a `UNUserNotificationCenter` method that raises on some input Dekto
  thinks valid would abort the process the same way. Dekto passes only bounded, non-empty
  strings and no trigger. The data value in user info may be empty; it is a dictionary
  value, not one of the centre's text setters.
- The behaviour cannot be tested without a desktop: the prompt, banners, sound, clicks
  and the System Settings entry go on the on-screen checklist.
