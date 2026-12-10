# File dialog

Open and save panels are sheets on a window, through which the person picks files to
open or names a file to save ([DLG-1](../../decisions/DLG-1.md)). The native half is
`dekto_gpui::file_dialog` (the queued request `Pending`, the `Panel` seam, the admission
of an answer into the session's handles) and the dialog path of the session's sheet
controller, `prompt::Controller::open_dialog`. The command queue is
`dekto_gpui::transport` (`Handle::dialog`, `Command::Dialog`). Requests, results, limits
and the handle table are `dekto_core::files`.

A panel is a sheet on the window that draws the request's root: the main window, or a
window the bundle opened beside it ([several windows](window.md#several-windows)). On
macOS the platform panel is AppKit's `NSOpenPanel` or `NSSavePanel` as a sheet
([AppKit panels](#appkit-panels)); on every other platform it shows none, and every
request that reaches it completes `unavailable`.

## Ordering

A request rides the same bounded FIFO as commits, alerts, clipboard and Linking work
([services](services.md#queueing)), so it reaches the controller only after every commit
submitted before it applied: a panel requested in the same handler that opens its window
finds that window open. `Handle::dialog` never blocks: a full queue completes
`submission`, and a closed one `window_closed` once the window is going and `stopped`
otherwise, as clipboard work does. While a replacing session waits for its first commit,
a panel request shows the session first, as an alert does
([window](window.md#session-replacement)); a request whose JS session already stopped
completes `stopped` (or `window_closed` once the window is going) without showing it, so
the window keeps the previous session's last frame. A replaced session's queued requests
complete `stopped`.

## Checks before a panel

In order, a request completes at once, without a panel, with:

1. `window_closed` once the main window closed or the controller was torn down for a
   quit;
2. `stopped` when its JS session stopped or its native session failed;
3. the request's own validation error (`dekto_core::files::DialogRequest::validate`):
   native checks again what dekto-js checked;
4. `permission_denied` without the packager's `file_dialogs` grant
   (`HostApiPolicy::file_dialogs`, on by default);
5. `window_closed` for a root that neither the main window nor an open window beside it
   draws (`SessionCore::windows`); the window that draws it is the panel's;
6. `busy` while the session's alert, About sheet or another panel is up.

## One native sheet per session

An alert, the About sheet and a panel exclude each other. The controller's shared
`sheet_open` flag is set while any of them is up; it withdraws the Edit items, Close
Window and About in every window of the session and stops a held Stepper
([menu bar](menu-bar.md#native-sheet-gate)). While a panel is up an alert completes
`submission`, the reply a second alert gets, and About does nothing. A refusal never
ends the sheet that is up.

## Showing a panel

The controller accepts the request, sets `sheet_open`, takes the panel's window's input as
for an alert (tooltip hidden, held press and reorder drag cancelled), and asks the `Panel`
seam to prepare inside that window's update: the seam finds what it needs there (on macOS the
`NSWindow`) and the work that ends its sheet, and shows nothing. The panel is
shown by `Prepared::begin` in a later main-thread task, outside every GPUI update,
because AppKit may call GPUI's window callbacks back from inside
`beginSheetModalForWindow:` and those borrow the app; a reentrant borrow panics. A quit
before that task runs drops it, so the panel is never shown.

## Answers

The panel answers with `Outcome`: the entries the person chose (`Chosen`, untrusted
paths in the panel's order), `Cancelled` or `Unavailable`. The controller accepts an
answer only while its own request is pending; a later answer finds nobody, because the
wait was dropped with the request. Then, with no controller borrow held:

- a cancellation, or a choice with no entry, resolves `null` (`DialogResult::Cancelled`);
- `Unavailable` completes `unavailable`;
- with the session failed it completes `stopped` and admits nothing;
- otherwise `file_dialog::resolve` admits the choice into the session's
  `dekto_core::files::Grants` under a short write lock, with no filesystem I/O. An open
  request admits a prefix: one entry unless it allowed `multiple`, ended by the first
  entry of a kind the request did not offer and by the table's own path and size rules.
  Open picks read (and write when the request said `writable`), folders list, and a
  save target writes, and reads only after a write to it succeeded. Paths reach JS only
  under the `reveal_picked_paths` grant. A choice of which nothing could be admitted
  completes `unavailable`.

The grants a choice is admitted to are the session's own table, `dekto_gpui::Session::files`,
which the runner makes per session and keeps a clone of for its file worker; the legacy
`application::run_with_environment` path makes a fresh table.

## AppKit panels

`file_dialog::macos::AppKitPanel` is the production `Panel` on macOS
(`file_dialog::native`). Its `prepare` finds the window's `NSWindow`
(`appkit::native_window`) and the work that ends its sheet (`prompt::end_sheet`, the
alert's `attachedSheet` / `endSheet:returnCode:` teardown). A window without an AppKit
view, such as GPUI's test window, prepares the `unavailable` answer and no sheet.

`begin` runs in the controller's own main-thread task. It creates the panel with
`+[NSOpenPanel openPanel]` or `+[NSSavePanel savePanel]` through a nullable `msg_send!`,
because objc2-app-kit 0.3.2 types both non-null and panics on the nil GPUI's authors say
AppKit can return (`gpui_macos/src/platform.rs:872-877`); a nil panel completes
`unavailable`. `macos.rs` is the module allowed `unsafe_code` for those two messages,
each with a `// SAFETY:` proof. It then applies the request's settings, in order:

| Setting                                  | Open                                                           | Save                                           |
| ---------------------------------------- | -------------------------------------------------------------- | ---------------------------------------------- |
| `canChooseFiles`, `canChooseDirectories` | from `files` / `folders`                                       | —                                              |
| `allowsMultipleSelection`                | `multiple`                                                     | —                                              |
| `resolvesAliases`                        | true: an alias opens its target, as in Finder                  | —                                              |
| `allowsOtherFileTypes`                   | —                                                              | false: a saved name keeps one of the types     |
| `nameFieldStringValue`                   | —                                                              | `defaultName`, when given                      |
| `canCreateDirectories`                   | true                                                           | true (New Folder)                              |
| `allowedContentTypes`                    | each extension's `UTType::typeWithFilenameExtension`, in order | the same; AppKit adds the first to a bare name |
| `message`, `prompt`                      | `message`, `buttonLabel`, when given                           | the same                                       |

An empty `types` sets no filter. An extension the system does not know maps to a
dynamic type (`dyn.…`), which still filters; were every extension to map to nil, the
panel shows unfiltered rather than offering nothing to choose. Nothing is logged then:
the `Panel` seam has no route to the session's diagnostics. A probe on macOS 27.2.1 found
that an unknown extension maps to a non-nil dynamic type, so the nil case has not been
seen. Then it calls
`beginSheetModalForWindow:completionHandler:` on the window.

The completion handler only posts the response code on a bounded channel; the
controller's task receives it and reads the answer there, never inside the AppKit
callback:

- only `NSModalResponseOK` reads a choice; every other code (Cancel, Abort when the
  panel could not show, a teardown's code) and a handler released without a code are a
  cancellation;
- an open panel's `URLs` become entries lazily, at most `MAX_PICKED_FILES`, as a prefix
  that the first URL that is not a `file:` URL or has no file path ends. Paths come from
  `NSURL::to_file_path` with the file system's own bytes, so a name that is not UTF-8
  still opens (`Grants` shows it with U+FFFD). A request that offers one kind gives
  every entry that kind, since AppKit lets the person choose only it (a document package
  chosen as a file stays a file); one that offers both reads the URL's
  `hasDirectoryPath`. Nothing touches the file system. URLs of which none gives an entry
  answer `Unavailable`;
- a save panel's `URL` gives the one target, `Unavailable` when it is not a `file:` URL
  with a path. On macOS 15 or later GPUI's double-extension workaround applies
  (`gpui_macos/src/platform.rs:972-983`, Zed issue 16969): a name of exactly three
  dot-separated parts whose last part starts the middle one (`a.txt.txt`, `a.sql.s`)
  loses its last part. Dekto adds one condition: with `types`, the middle part must be
  one of them (ASCII case-insensitive), so `a.txtx.txt` under `["txt"]`, which the panel
  produced on purpose, stays. The rule has a cost: the stripped name is not the one the
  panel asked "Replace?" about. A person who means `a.txt.txt` gets `a.txt`, and if
  `a.txt` exists, the app's write replaces it without that question (GPUI has the same
  risk). Whether macOS still doubles names with `allowedContentTypes` set has not been
  checked; if it no longer does, the rule can go.

The admission rules of [Answers](#answers) then apply to every path, which stays
untrusted.

## Window close, quit and replacement

A panel is the controller's sheet, so the alert's teardown ends it
([alert](alert.md#window-close-and-quit)). `Exit::quit` and the main window's closure
resolve the pending request `window_closed` at once, end the panel's sheet in a later
main-thread task and only then quit. Replacing the session retires its controller: the
pending request resolves `window_closed`, after the window's update, and the next
session's controller ends the sheet, also when the panel was on a window beside the main
one, which the replacement removes. Nothing is admitted for a request resolved this way.

The controller's one window-closed observer also watches the window a panel is on. When
that window beside the main one closes (a commit's `close_window`, or the platform), the
pending request resolves `window_closed` at once and its sheet joins the sheets a
replaced session left (`Controller::end_inherited`): a later main-thread task ends it,
unless a quit or a replacement that comes first ends or passes it on. AppKit keeps a sheet
attached to a window GPUI already removed, so the sheet is ended through the `NSWindow`
retained when the panel was prepared. The controller is not closed: the next request
shows its panel as usual. Another window's closure leaves the panel up. The person cannot
close the panel's window while the sheet is attached: AppKit disables its close button,
and `sheet_open` withdraws Close Window in every window of the session.

## Testing

`file_dialog/tests.rs` (a module of the crate's tests) drives the controller with
`tests/session_support.rs`'s `RecordingPanel`, a seam that records each request, hands
its answer to the test and logs "show panel" and "end panel" beside the runner's quit.
It panics if a panel is shown inside an app update. The session tests use the production
process wiring (`Stage`) for ordering, the sheet gate, held sessions and replacement;
`file_dialog/window_tests.rs` uses it for panels on windows beside the main one, and the
`RecordingPanel` records the window each panel was prepared on. `headless::Headless`
runs the platform panel, which answers `unavailable` on GPUI's test window, so it shows
only a panel's side effects there, such as the tooltip of its window dismissed;
`headless::Sessions` shows no panel through a seam, so replacement uses `Stage`. The pure admission, `file_dialog::resolve`, is tested without a window.

The AppKit panel's rules are plain functions in `file_dialog/macos.rs` (`open_settings`,
`save_settings`, `answered`, `opened`, `saved`, `undoubled`, `content_types`), tested in
`file_dialog/macos/tests.rs`, a macOS-only module of the crate's tests. Creating a panel
needs a window server and showing one a person, so neither runs in `pnpm check`; the
on-screen checklist covers the sheet, the filter, the save name and quitting with a panel
up.

## Not verified on screen

Nobody has yet run a panel on screen; the checklists are from the units that built the
AppKit panel and the panels beside the main window. Not seen:

- the sheet on the main window and on a window beside it, and the main window staying
  usable while a panel is on another;
- the filter greying files, an unknown extension's dynamic type included;
- the extension AppKit adds to a bare save name, and whether names are still doubled;
- `endSheet:returnCode:` ending a panel at quit, at a `dekto dev` reload with the panel on
  a window beside the main one, and when a commit closes the panel's window, and the
  completion handler firing for that teardown code;
- AppKit disabling the close button of the panel's window;
- a document package chosen when the request offers files and folders, which reads as a
  folder if its URL ends in a slash.

## Invariants

- At most one native sheet per session; a panel is never requested while one is up.
- Every queued request completes exactly once; the completion never waits on JS.
- No panel is shown inside a GPUI update, render, layout or paint; nothing waits on JS
  or on the file system.
- Only an answer to the pending request admits handles, and only into its own session.
- An AppKit callback only posts on a bounded channel; the controller's task reads the
  panel's answer.

Stage IDs: DLG-1
