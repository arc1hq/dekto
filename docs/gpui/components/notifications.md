# Notifications

System notifications are macOS banners and Notification Center entries an app posts, plus
the clicks on them that come back to JS ([NTF-1](../../decisions/NTF-1.md)). Apps use the
`Notifications` facade ([host APIs](../../host-apis.md#notifications)), which calls the
host members `notifications` and `listenNotifications`
([host contract](../../host.md#notifications-host-interface-9)). Requests, results, clicks,
limits and rate kinds are dekto-core's (`dekto_core::NotificationCommand`,
`NotificationResult`, `NotificationResponse`, `NotificationField`). The native half is
`dekto_gpui::notifications`: the process's notification slot, the `Platform` and `Centre`
seam, the order a call runs in, and on macOS the `UNUserNotificationCenter` adapter in
`notifications/center.rs`. The command queue is `dekto_gpui::transport`
(`Handle::notification`, `Command::Notification`).

Notifications belong to the process, not to a window or a session. A request names no
root, the centre and its rate buckets outlive every session, and a click goes to the
session whose JS runs when it arrives, whichever session posted the notification.

## Modules

| Module                    | Owns                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `notifications.rs`        | `Notifications`, the process's one GPUI global: whether the centre is installed, the process-wide rate limiter, the queue of second steps (`FOLLOW_UP_QUEUE`) and the click queue (`RESPONSE_QUEUE`), each with the foreground task that empties it. The `Platform` and `Centre` seam, `create`, `execute`, `at_quit` and `remove_all_delivered`. `NotificationResponses`, the public click sink |
| `notifications/center.rs` | The macOS platform `System`: the eligibility guard, `SystemCentre` (the centre's calls and their completion blocks), the `DektoNotificationDelegate` class, the content a post sets, and `Once`. Compiled in every macOS build, tests included. One of the `dekto-gpui` modules allowed `unsafe_code` ([window](window.md#quit))                                                                 |
| `transport.rs`            | `Options::notification_responses`, `Options::remove_delivered_notifications_at_quit`, `Command::Notification` and `Handle::notification`                                                                                                                                                                                                                                                         |
| `session.rs`              | `run_process` creates the slot with `notifications::native()` before the main window opens; `Commands::notification` runs or refuses a queued call                                                                                                                                                                                                                                               |
| `application.rs`          | `install_shutdown`'s quit observer calls `notifications::at_quit` before the shutdown hook                                                                                                                                                                                                                                                                                                       |

On any other platform `notifications::native()` is `Unavailable`, whose `install` answers
`None`, so every call answers as in a process outside a `.app`.

## The eligibility guard

Outside a `.app`, the first touch of `UNUserNotificationCenter` raises
`NSInternalInconsistencyException` ("bundleProxyForCurrentProcess is nil") inside
`dispatch_once`, and the process aborts with SIGABRT. Nothing in the process can catch
it: not an `@try`, not objc2's exception catching, not `catch_unwind`. A bare executable
with an Info.plist embedded in `__TEXT,__info_plist` has a bundle identifier and aborts
the same way, so GPUI's own guard (a bundle identifier is present) is not enough. The
probe behind this is in NTF-1.

`center::System::install` therefore starts with the guard, before the centre's class is
named. `center::process_eligible` reads `NSBundle::mainBundle()` and passes its
`bundleIdentifier` and `bundlePath` to `center::eligible`: the identifier must be present
and non-empty, and the path's extension must be `app`, compared ASCII
case-insensitively. Otherwise `install` returns `None` and nothing of UserNotifications
was touched. The guard reads the process layout, which no bundle can change. A `.app`
whose executable is a symbolic link passes, because the main bundle is the link's `.app`;
that is what `dekto dev`'s dev app relies on ([dev.md](../../dev.md#notifications-under-dekto-dev)).

The guard is inferred from eight probe runs on one macOS version. A gap in it would abort
the process, which is why the centre is installed at first use and never at launch.

## First use

`run_process` creates the slot (`notifications::create`) before the main window opens. It
touches nothing of the platform. The first `Command::Notification` of any session, of any
op, `listen` included, calls `Platform::install` once. The outcome holds for the process:
an installed centre is kept, and a refusal makes the slot unavailable for good, never
asked again. With `HostApiPolicy::notifications` false the slot is unavailable from its
creation and the platform is never asked.

Installing takes `currentNotificationCenter`, makes a `DektoNotificationDelegate` whose
one ivar is the click sender, and sets it as the centre's delegate. The delegate property
is weak, so the installed centre keeps the delegate for the process's life. Installing
prompts nothing.

A gap in the guard can then crash only an app that uses notifications, at the moment it
first does. Installed at launch, with the policy on by default, the same gap would crash
every packaged Dekto app. The cost: a click on a notification left from an earlier launch,
made before this launch's JS has made a notification call or added a click listener, finds
no delegate and is lost. The facade sends `listen` when the first listener is added, so an
app that adds one in its root component installs the centre in its first commit's turn.
The click that launched the app is never delivered.

## Never GPUI's notification functions

`dekto-gpui` never calls GPUI's `show_system_notification`,
`dismiss_system_notification` or `on_system_notification_response`. The centre has one
weak delegate slot, and GPUI's macOS code sets its own delegate the first time any of
them runs, after which clicks no longer reach Dekto. GPUI's first show also prompts on
its own. The pin-upgrade checklist in the [README](../README.md#ordered-pin-upgrade-checklist)
searches a new GPUI for callers of these functions and of `setDelegate:`.

## Running a call

`Handle::notification(command, stopped, complete)` try-submits the call to the main
thread's FIFO behind every commit submitted before it, as clipboard work goes
([services](services.md#queueing)). It never blocks: a full queue completes
`submission`, and a closed one `window_closed` once the window is going and `stopped`
otherwise. A replaced session's queued call completes `stopped`. A call of a session that
is still held for its first commit runs at once and does not show the session: it needs
no surface.

On the main thread, `notifications::execute` runs a call in this order:

1. The session's `stopped` flag is set: `stopped`. Nothing is touched and no centre is
   installed.
2. The process has no slot, as in a test harness that made none: the call is answered as
   in an unavailable process (step 4).
3. The first call installs the centre ([first use](#first-use)).
4. Unavailable: `listen` resolves, `get_permission` resolves `"unavailable"`, and
   `request_permission` and `post` reject `unavailable`. No token is taken and no field
   is checked.
5. `NotificationCommand::validate` checks a post's fields again, after the engine did.
6. One token from the process's post bucket (`post`) or permission bucket
   (`get_permission`, `request_permission`), on the GPUI executor's clock; `listen`
   takes none. An empty bucket is `rate_limited`, whichever session emptied it.
7. The op:
   - `listen` resolves.
   - `get_permission` reads the settings; the completion settles the reply on the
     system's thread.
   - `request_permission` asks for Alert and Sound. An `NSError` rejects
     `notification_failed`. Otherwise a second step reads the permission on the main
     thread and resolves it. A refusal without an error is no error: the read answers
     `denied`.
   - `post` takes the app's id, or `Centre::new_id` (an `NSUUID` string), then reads the
     permission. Anything but `Granted` rejects `not_allowed` on the completion's
     thread, and nothing is added. `Granted` queues a second step that checks `stopped`
     again and adds the request. An add error in `UNErrorDomain` with code 1
     (`UNErrorCodeNotificationsNotAllowed`) rejects `not_allowed`; any other rejects
     `notification_failed`. Success resolves the id.

A second step rides the bounded `FOLLOW_UP_QUEUE` to one foreground task. A completion
that finds the queue full rejects its call `busy`; one that finds the slot gone, at the end
of the process, rejects `stopped`. `notification_failed` carries no detail: the
`NSError`'s domain and code stop at the adapter (`OsError`), and nothing reports them.

## Posting

`center::plan` decides what a post sets on its `UNMutableNotificationContent`, in order:

- the title, always (never empty);
- the subtitle and the body, each only when non-empty: the setters are non-null, and an
  empty one is what an unset one is;
- the data, empty or not, as user info `{"dekto.data": data}`;
- `UNNotificationSound.defaultSound` when `sound` is true.

The request is `requestWithIdentifier:content:trigger:` with the id and a nil trigger,
which asks for delivery at once. A request with the id of a delivered notification asks
macOS to replace it. The centre only ever receives bounded strings and that nil trigger: a
centre method that raised on its input would abort the process as the missing bundle
does.

Every completion block holds its `done` in a `center::Once`: called at most once, from
any thread. A block the system releases without calling it settles `done` with a fallback,
`denied` for a permission read and an `OsError` of another domain with code 0 for a
request or an add (so `notification_failed`). A reply therefore always settles, and a lost
completion never holds one of the session's pending slots. Apple documents no such
release; the fallback is defensive.

## Clicks

The delegate's `userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:`
counts only `UNNotificationDefaultActionIdentifier`, a click on the notification. No
categories are registered, so no other action is expected, and one that comes is ignored.
The id is the request's identifier, and the data is the user info's `dekto.data` entry
when that is an `NSString`. `center::clicked` checks each against its cap by UTF-16 length
before converting it: an id over `MAX_NOTIFICATION_ID_BYTES` drops the click, and data
over `MAX_NOTIFICATION_DATA_BYTES`, or not a string, becomes `None`.
`Responses::offer` then checks the converted text with `NotificationResponse::from_os`
and `try_send`s it on the bounded `RESPONSE_QUEUE`; a full queue drops the click. The
callback calls the system's completion handler on every path and does nothing else.

One foreground task takes the clicks in arrival order and calls
`Options::notification_responses` on the main thread. The runner fills that sink once
per process and routes each click to the session whose JS runs
([host contract](../../host.md#notifications-host-interface-9)).

`userNotificationCenter:willPresentNotification:withCompletionHandler:` answers Banner,
List and Sound, asking macOS to show a post while the app is frontmost as it would in the
background. A notification posted without a sound has none to play.

A click changes no window. The delegate does not activate the app, unminimise or show a
window; JS decides what to show, in a menu-bar-only app too.

## Quit

`Options::remove_delivered_notifications_at_quit` (default false) asks the process to
remove its delivered notifications from Notification Center when it quits. `at_quit`
runs inside `install_shutdown`'s quit observer, before the shutdown hook, because the
runner's hook ends the process. It calls `removeAllDeliveredNotifications` only if this
process installed the centre, and never installs it. A process without a shutdown hook
removes nothing. The runner sets the option for `--dev` only: a click on a notification
a dev run left behind would start the dev app with no arguments
([dev.md](../../dev.md#notifications-under-dekto-dev)).

Otherwise Dekto removes nothing at quit, and replies still pending are dropped with the
sessions' queues. With the option set, `removeAllDeliveredNotifications` removes every
delivered notification of the bundle id, so two `dekto dev` runs of one app share them.

## Limits

| Limit                               | Value          | Where      | Meaning                                                           |
| ----------------------------------- | -------------- | ---------- | ----------------------------------------------------------------- |
| `MAX_NOTIFICATION_TITLE_BYTES`      | 1,024          | dekto-core | title, UTF-8 bytes, not empty, no C0 control                      |
| `MAX_NOTIFICATION_SUBTITLE_BYTES`   | 1,024          | dekto-core | subtitle, no C0 control                                           |
| `MAX_NOTIFICATION_BODY_BYTES`       | 4,096          | dekto-core | body, no C0 control but line feed and tab                         |
| `MAX_NOTIFICATION_ID_BYTES`         | 256            | dekto-core | id, not empty, no C0 control                                      |
| `MAX_NOTIFICATION_DATA_BYTES`       | 4,096          | dekto-core | data, no NUL                                                      |
| `MAX_PENDING_NOTIFICATION_REQUESTS` | 8              | dekto-core | calls in flight per session; the engine refuses one more `busy`   |
| `NOTIFICATION_POST_BURST`           | 10             | dekto-core | posts the process's bucket holds                                  |
| `NOTIFICATION_POST_INTERVAL`        | 3 s            | dekto-core | one post token refills per interval                               |
| `NOTIFICATION_QUERY_RATE`, `_BURST` | 10 a second, 2 | dekto-core | permission reads and requests, per process                        |
| `MAX_QUEUED_NOTIFICATION_RESPONSES` | 16             | dekto-core | clicks a session's JS has not taken; a later one is dropped       |
| `FOLLOW_UP_QUEUE`                   | 32             | dekto-gpui | second steps waiting for the main thread; one more rejects `busy` |
| `RESPONSE_QUEUE`                    | 16             | dekto-gpui | clicks waiting for the foreground task; one more is dropped       |

No TypeScript mirrors any of them: native refuses, and the facade checks no limit.

## Threads

- Every centre call is made on the main thread and is expected to return at once (the
  centre's calls are asynchronous; that none blocks is not verified). The main thread never
  waits on a completion or on JS.
- Completions and delegate callbacks run on the system's threads. Each settles a reply,
  or posts on a bounded channel, and returns; a foreground task takes the second steps
  and the clicks to the main thread. This is the quit event handler's pattern
  ([window](window.md#quit)).
- Replies are owned endpoints any thread completes once.
- Nothing in a render, layout or paint path touches notifications. A notification emits
  no batch, op or revision.

## Testing

- **Rules** (`dekto-core`'s `host_api/notification/tests.rs`): each field's cap at the
  limit and one byte over, the character rules, the permission mapping and the buckets
  on an injected clock.
- **Execution** (`src/notifications/tests.rs`, with a fake `Platform` and `Centre` that
  record calls and hold each `done` until the test completes it): nothing is touched
  before the first call; `listen` installs once and takes no token; an ineligible
  process is never asked again; policy off and no slot answer unavailable; a stopped
  session's call reaches nothing; a post is checked after the install and before its
  token; the buckets are shared across sessions; each op's answers and refusals, out of
  order too; a full second-step queue rejects `busy` and a gone slot `stopped`; clicks
  reach the sink in order on the main thread, bounded, and a full queue drops them;
  removal never installs; the dev quit removes before the shutdown hook only once
  installed. The queue tests drive `Headless`: a call runs behind every commit queued
  before it, a full or closed queue refuses at once, a held session's calls are
  answered without showing it, and a superseded session's queued call completes
  `stopped`.
- **The guard in this process** (macOS). `src/notifications/center/tests.rs` checks
  `center::eligible` on identifier and path pairs and that the test binary itself is not
  eligible; `the_production_platform_is_unavailable_in_a_test_process`, in
  `src/notifications/tests.rs`, sends every op through `notifications::native()`. Without
  the guard the test binary aborts. `center/tests.rs` also tests the plain rules
  (`plan`, user info, `text`, `bounded`, `clicked`, `os_error`, `new_id`, `Once`) without
  the centre.
- **Harnesses.** `Headless` makes no slot of its own, so its calls answer as
  unavailable unless the test creates one with a fake platform.
  `headless::Sessions` makes the slot with the production platform, as `run_process`
  does, so the runner's tests and `dekto-runner-headless` reach the real guard.
- **Engine** (`dekto-js`'s `src/tests/notifications.rs` and `session/notification_tests.rs`):
  admission, decoding, `busy` at 8, wrong-kind and lost replies, the click lane's bound,
  and fatal paths.
- **Runner** (`dekto-runner`'s `src/tests/notifications.rs`, and
  `outside_a_dot_app_notifications_are_unavailable_and_the_runner_says_why_once` in
  `tests/dev.rs`): a real bare runner answers `unavailable` to every op, prints the
  `[notifications]` line once over two sessions, and exits 0, the end-to-end proof that
  the guard keeps the abort unreachable. Clicks follow the session whose JS runs.
- **Facade and gallery:** `packages/dekto/src/notifications.test.ts` and the gallery's
  Notifications card (`examples/gallery/src/notifications.test.tsx`), against a test
  double of the host members.

No test runs inside a `.app`. Only the guard keeps the suites away from the notification
daemon, so a test that ran inside one could register its bundle with it.

## Not verified

Nobody has watched any of this on screen. The probe created the centre and read its
settings in a `.app` without a window; everything past that needs a real bundle, a
window server and a person, and none of it runs in `pnpm check`:

- the permission prompt, what it names, and the answer it records;
- banners, Notification Center entries and sound, while the app is frontmost and while it
  is not;
- that a post with the id of a delivered notification replaces it;
- that a click reaches the delegate when it was set at first use, and what macOS does
  with the app and a minimised window on a click (activation is expected, not checked);
- whether macOS lets an ad hoc signed app, or the unsigned dev app, ask for permission
  and post;
- that `UNErrorDomain` code 1 is the code for an app macOS does not allow;
- that `removeAllDeliveredNotifications` reaches the notification daemon before the
  dev runner's shutdown hook ends the process;
- that no centre call blocks the main thread;
- whether the system ever releases a completion block without calling it.

Until someone checks them on screen, these are expectations, not facts.

## Invariants

- The centre's class is never named in a process the guard refuses.
- The centre is installed at the first notification call or never; never at launch, and
  never by a quit.
- No render, layout or paint path touches notifications, and nothing waits on JS or on a
  system completion.
- Every call's reply settles exactly once, whatever the system does with its completion.
- Clicks are bounded before they are converted, and a full queue drops them; a system
  callback never waits.
- Rate buckets are the process's: a reload or an update apply never refills them.
- `dekto-gpui` never calls GPUI's notification functions.

Stage IDs: NTF-1
