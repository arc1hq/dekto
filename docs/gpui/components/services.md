# Services

Native services that JS reaches without touching the node tree: the window environment
(appearance, viewport, scale, titlebar and locale, read by hooks such as
`useWindowDimensions` and `useTitlebar`), and the explicit `Clipboard` and `Linking`
APIs. Native sampling is `dekto_gpui::environment` (`capture`, `Controller`), Clipboard
`dekto_gpui::clipboard`, Linking `dekto_gpui::linking` (`Admission`, `execute`,
`native`). Policy, limits and error codes are `dekto_core::host_api` (`HostApiPolicy`,
`HostApiError`, the rate constants). The JS facades are
`packages/dekto/src/environment.ts`, `clipboard.ts` and `linking.ts`. The app-facing
contract (methods, results, error codes, URL grammar, busy slots, policy defaults) is
[host-apis.md](../../host-apis.md); this doc holds the native side. Open and save panels
are in [file dialog](file-dialog.md) and notifications in
[notifications](notifications.md); file reads and writes run on the runner's worker
([host.md](../../host.md#files-host-interface-9)), not in dekto-gpui.

## Environment

Before JS starts, `run_with_environment` captures the root's effective window
appearance, logical content viewport and device scale on the main thread. The initial
revision is zero and the font scale is exactly one; invalid initial values fail
startup. Bounds and appearance observers share a 100 ms minimum publication interval
(`environment::INTERVAL`), with one fixed trailing deadline and the newest pending
sample. Movement alone sends nothing; device scale changes do publish. An invalid later
sample keeps the last good value and is reported once per invalid episode. Revision
exhaustion is reported once and keeps the final snapshot. Window close and a fatal
apply cancel the observers and timers. Each window the bundle opens beside the main one
has its own controller under its own root, with its own revisions, and publishes
through the main window's callback ([window](window.md#several-windows)). The titlebar
fields (height and leading space) are in [window](window.md#titlebar).

`RunHooks::environment` receives owned later snapshots outside rendering, and the
runner forwards them to `dekto_js::Handle::environment`. A single retained value
bridges the initial capture and engine attachment: after spawn the runner flushes it
without overwriting a newer pre-attachment sample with the startup one. Later
publications replace the engine's independent latest slot. Windows beside the main one
open only after the engine is attached, so their samples are always forwarded directly.
Legacy `run` keeps its ready callback signature and discards the initial snapshot.

## Clipboard

`Clipboard.setString` submits one plain-text item of at most 1,048,576 UTF-8 bytes
(`host_api::MAX_CLIPBOARD_BYTES`); lone surrogates and oversized strings reject before
the native payload copy, and success means best-effort GPUI submission. There is no
bounded clipboard reader yet, so `getString` never calls the platform reader, with or
without a read grant. Packagers set grants in `dekto_gpui::Options::host_api_policy`;
bundles cannot change them. Clipboard calls share one native-clock bucket of 10
admissions per second with a burst of 2 (`HOST_API_QUERY_RATE`,
`HOST_API_QUERY_BURST`). Native Edit menu Copy and Paste and text selection are
independent of this service ([menu bar](menu-bar.md#edit-menu)).

## Linking

Native launch policy allows HTTPS by default; HTTP and address-only `mailto` need
`HostApiPolicy::allow_http` and `allow_mailto`, and a denied query resolves `false`
without handler discovery. The macOS adapter builds an `NSURL` from the exact
core-checked input and requires an identical absolute serialization, matching scheme,
host and port, and no credentials or base URL; a parsing disagreement rejects
`invalid_argument`. The same retained object is queried or opened. A query asks
`NSWorkspace` for a handler. An open resolves only when the OS returns a real BOOL
acceptance and rejects `open_failed` otherwise. Other platforms reject `unavailable`.
No URL enters diagnostics.

Native elapsed time drives the limiter. Queries have their own bucket at Clipboard's
rate; opens allow 1 per second with a burst of 1 and 60 admissions per session
(`HOST_API_OPEN_RATE`, `HOST_API_OPEN_BURST`, `MAX_SESSION_URL_OPENS`), counting later
OS failures, and the sixtieth admitted open still runs. Full or closed transport
consumes no rate token. Clipboard and Linking use the same core limiter implementation.

## Queueing

Clipboard writes, Linking requests and file panel requests
([file dialog](file-dialog.md#ordering)) run in the bounded commit and alert FIFO
([alert](alert.md#ordering)); clipboard and Linking work may run while an alert sheet is
up. Queued work keeps
its admission ordinal and rechecks policy, root and fatal or window liveness before any
OS call, so work is cancelled before it runs on window close (`window_closed`), fatal
session revocation or a channel closed while the window stays, as a
[replacement](window.md#session-replacement) does (`stopped`). A full queue rejects promptly. Tests use mock handler and open seams and
never open real apps; system-call latency and real browser opening have not been
checked on screen.

## Invariants

- No environment sampling or service call runs in render, layout or paint, none waits
  on JS, and native layout and scrolling never wait for it.
- Grants are native only; a bundle cannot widen them.
- Every service call is rate-bounded and admitted before it reaches the queue.

Stage IDs: H2a, H2b, H3b, H4a, H4b, H7
