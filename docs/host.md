# Dekto host interface version 10

This is the contract between the JS engine crate (`dekto-js`) and the JavaScript that
runs inside it (`packages/dekto` and app bundles). `docs/protocol.md` defines the data
that crosses; this file defines the functions it crosses through and the environment a
bundle can rely on. Both sides change together with this file.

Native constructs startup, event and fatal payload fields (including array entries) as own
writable, enumerable and configurable data properties before any documented freezing, so
inherited prototype setters cannot intercept their construction.

## Bundle

- A bundle is one classic script (not an ES module), evaluated once as global code. Only a
  runtime started for development evaluates more: [refresh scripts](#refresh-scripts).
- It must not assume Node or a browser. The only globals beyond the ECMAScript standard
  library are the ones listed here and in [Environment](#environment). There is no
  `window`, `document`, `process`, `require`, `module` or `navigator`.
- Host interface 7 adds the web globals `Event`, `EventTarget`, `AbortController`,
  `AbortSignal`, `URL`, `URLSearchParams`, `TextEncoder`, `TextDecoder`, `fetch`,
  `Headers`, `Request` and `Response`, which `crates/dekto-js/src/web.js` defines before
  the bundle runs ([Web globals](#web-globals-host-interface-7)).
- Host interface 10 adds the stream globals: `ReadableStream`, `WritableStream`,
  `TransformStream`, their reader, writer and controllers, `TextDecoderStream`,
  `TextEncoderStream`, `CountQueuingStrategy` and `ByteLengthQueuingStrategy`. It also adds
  `crypto`, `Crypto`, `structuredClone`, `Blob`, `File`, `FormData`, `WebSocket`,
  `MessageEvent` and `CloseEvent`. All of them load on their first use
  ([Globals that load on first use](#globals-that-load-on-first-use-host-interface-10)).
  From it on, `fetch` resolves at a response's head, `response.body` streams, some network
  errors have a `cause` and `TextEncoder` has `encodeInto`.
- `process.env.NODE_ENV` and similar must be replaced at bundle time.
- `Intl` is absent in the current engine. Do not rely on it.

## `globalThis.__dekto`

A non-writable, non-configurable property. Its own members are non-writable.

| Member        | Signature                                                              | Behaviour                                                                                                                                                                                                                                                                                                                          |
| ------------- | ---------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `startup`     | `Startup` (frozen plain data)                                          | The native startup message: `{ version, roots, environment, fonts }`. Roots are already registered.                                                                                                                                                                                                                                |
| `acknowledge` | `(ack: Acknowledgement) => void`                                       | Call exactly once before the first commit, with the protocol version the JS side implements. Throws `Error` if the version differs from `startup.version` or if called twice. A version mismatch stops the session.                                                                                                                |
| `commit`      | `(batch: Batch) => void`                                               | Decodes the batch synchronously and queues it for the main thread. Returns before it is applied. Throws `TypeError` (message names the path and reason) if decoding fails; throws `Error` if called before `acknowledge`, re-entrantly from inside a decode, or after the session has stopped. A decode failure stops the session. |
| `caught`      | `(value: unknown) => void`                                             | Hands native a value the bundle caught; the renderer passes every error React reports, before it throws an uncaught one again (see Heap exhaustion). The engine's out-of-memory values stop the session and native logs them; any other value is ignored. Never throws.                                                            |
| `listen`      | `(handlers: { event(e: Event): void; fatal(e: Fatal): void }) => void` | Registers the receivers for native messages, replacing any previous registration. Events that arrive with no listener are dropped.                                                                                                                                                                                                 |

`Fatal` is one of:

| Shape                                                   | Meaning                                                                 |
| ------------------------------------------------------- | ----------------------------------------------------------------------- |
| `{ kind: "apply", error: ApplyError }`                  | The main thread rejected a batch.                                       |
| `{ kind: "decode", message: string }`                   | A `commit` call failed to decode. Delivered after the throw, as a task. |
| `{ kind: "version", expected: number, actual: number }` | `acknowledge` was called with the wrong version.                        |

Once the session has stopped, `commit` always throws and no further events are
delivered. `fatal` is called at most once. Recovery is a fresh runtime. A native process
may start one in the same window: the old session's pending results, alert included, are
then never delivered to either runtime (`docs/gpui/components/window.md`).

### Alert service (protocol v28)

`__dekto.alert(request): Promise<AlertResult>` is an immutable host member.
TypeScript exposes the full global as `ServiceHost`; `Host` remains the renderer's
commit/event surface so renderer-only test doubles need no service implementation.
It requires acknowledgement, exactly one native startup root, and an explicit matching
`root`. It throws synchronously on invalid data, Busy, stopped/reentrant admission,
or token exhaustion. Ordinary alert decode errors restore availability and keep the
session running; OOM and uncatchable interrupts retain the heap-exhaustion policy.
Alert calls emit no batch and never change the tree revision.

The exact request is `{ root, title, message?, buttons, level, preferred? }`.
`level` is `"info" | "warning" | "critical"`; `buttons` has 1–3 exact
`{ text, style? }` objects, with style `"default"` (what an absent one is), `"cancel"`
(at most one) or `"destructive"`. `preferred`, when present, is the zero-based index of
the button Return answers; one past the last button, or of a cancel or destructive
button, is refused ([HUE-1](decisions/HUE-1.md)).
Unknown keys, symbols, nonenumerable unknown keys, arrays as objects, and present
undefined optional values are rejected. Title is at most 4096 UTF-8 bytes, message
16384, each nonempty label 256; combined strings are at most 21248 bytes, bounded
before native display-string copying. Empty message becomes absent. Title or message
must be nonempty. Lone surrogates and NUL are rejected; labels also reject CR/LF.

One slot per runtime covers submission, native presentation and completion awaiting JS.
A native-generated monotonic `AlertRequestId` is distinct from node IDs and never
crosses the JS API. Native replies use `Handle::alert_result(id, result)`;
stale/duplicate tokens are refused. A dedicated reliable slot retains at most one
reply independently of event queue capacity. Promise resolvers stay on the JS thread.

Completion is a later native task, after the current turn and its microtask drain.
Fatal/shutdown takes precedence and discards pending resolvers/results. A runner
quit or window close first resolves a pending alert `window_closed` and ends its
sheet (`docs/gpui/components/alert.md`, "Window close and quit"); shutdown may still discard that result. Completion
rotates with environment delivery and ordinary Events and can overtake queued node events:
there is no total ordering or text-sealing guarantee between service tasks and
node events. EventLog's ordering among node events is unchanged. The slot is
released before resolving, so a Promise reaction can open the next alert.

Success resolves `{ kind: "button", index }` (zero-based) or
`{ kind: "dismissed", reason: "window_closed" | "native_cancelled" }`.
Failures reject an Error with stable `code: "invalid_button" | "submission"`.
Native indices outside the request's button count become `invalid_button`.
The result fields and the Error's `message` and `code` are defined as own enumerable data
properties, so inherited setters on `Object.prototype` or `Error.prototype` cannot
intercept, swallow or replace them. One `[[Set]]` remains: rquickjs 0.14 assigns `message`
while creating the Error, so an inherited `message` setter still runs once. `message` is
redefined afterwards, and if that setter throws, the Promise rejects with the thrown
value instead of staying pending.
The runner presents each accepted request as a native window-modal sheet, through
GPUI's `Window::prompt` or, with a destructive or preferred button on macOS, as Dekto's own
`NSAlert` (`docs/gpui/components/alert.md`, "Keys and the first focus"); commits and alerts
share one ordered command queue, so an alert never overtakes an earlier commit (`docs/gpui/components/alert.md`, "Ordering"). A JS alert submitted during the native About sheet waits for About to close; closing the window or quitting instead dismisses that waiting alert as `window_closed`.
The public facade is
`Alert.alert`, which throws what the member throws, and `Alert.show`, which rejects with it
(`docs/gpui/components/alert.md`, "JS API").

### Clipboard, Linking and environment (protocol v31)

The full `ServiceHost` additionally declares immutable members:

```ts
clipboard(request: {root: number; op: "get_string"}): Promise<string>;
clipboard(request: {root: number; op: "set_string"; text: string}): Promise<undefined>;
linking(request: {root: number; op: "open_url"; url: string}): Promise<undefined>;
linking(request: {root: number; op: "can_open_url"; url: string}): Promise<boolean>;
getEnvironment(root?: number): EnvironmentSnapshot;
listenEnvironment(listener: (snapshot: EnvironmentSnapshot) => void): void;
```

`startup` is exactly `{version, roots, environment, fonts}` as specified in protocol.md.
Its nested snapshot/window and its `roots` and `fonts` arrays are frozen own data. The
`fontFamily` style handler reads `fonts` once, at the first family name a style sets, and
checks that name and every later one against it ([fonts.md](fonts.md#naming-a-family-in-a-style)). Host 3 is a documentation revision;
protocol acknowledgement remains the only compatibility handshake. Clipboard writes go
to the platform clipboard, and macOS has a Linking adapter. Clipboard reads never reach the platform: denied by default, and `unavailable` even with a
native read grant. On platforms without a Linking adapter, Linking requests reject
`unavailable` on a later task.

Clipboard and Linking each have one independent reliable slot, including decoding,
submission, native execution and completion awaiting JS. Get/set share Clipboard's
slot and open/query share Linking's; concurrent calls can reject busy even below rate
limits. Alert retains its own slot. Admission checks running/acknowledged/reentrant
state and slot availability before payload property reads. Ordinary malformed service
calls restore availability and are recoverable, unlike commit decode failures. Heap
exhaustion keeps the existing fatal policy. Native-generated tokens never wrap.

Reserve reply storage and JS-thread Promise resolvers before nonblocking submission.
A full main-thread FIFO rejects submission rather than blocking JS. Successfully
submitted commands share commit/Alert ordering and never overtake an earlier commit.
Launching an Alert sheet lets the FIFO continue; explicit Clipboard/Linking APIs may
operate while the sheet is up. Slot release precedes Promise settlement so reactions
can submit another request. No resolver or engine handle crosses threads.

Results settle in later native tasks after the current task and its microtasks.
Native turns rotate through Alert, Clipboard, Linking, Dialog, the [quit question](#quit-requests-host-interface-10),
environment, update status, native
module replies and events (one queue, in the order they were posted), notification
replies, notification clicks, file completions (in completion order), the heads, body
parts and failures of HTTP responses (in the order they arrived), the openings, messages and
ends of [sockets](#what-native-guarantees-for-sockets) (likewise), a [refresh script](#refresh-scripts) and ordinary events, skipping sources with nothing pending. At most one source is delivered per native turn,
followed by microtasks, preserving native/timer/immediate fairness. Fatal/shutdown wins and
clears resolvers/results without running JS. Close rejects window_closed while JS is
still active; shutdown may discard that rejection. A request whose session takes no more
work while its window stays rejects stopped. Shared native liveness revokes queued
OS effects before execution. Ordinary node EventLog ordering remains unchanged;
service results and environment samples have no tree revision fence and may overtake
queued node input.

The environment lane retains the latest snapshot of each root independently of
EventLog capacity, including samples between initial capture and JS attachment: the
startup root's always, and at most `MAX_ENVIRONMENT_ROOTS - 1` (31) window roots. Initial native capture
precedes spawn/evaluation. Bounds/appearance publication is throttled to once per 100 ms
with one trailing sample, never driven by paint or JS polling. Rust layout/scrolling
continue immediately. Same-size movement sends nothing; scale-only or appearance-only
changes publish. Revisions are compared per root, and stale/equal ones are ignored;
invalid values retain the last good snapshot. JS takes pending samples in admission
order, one per environment turn. Native admission accepts a snapshot of any root below
`FIRST_NODE_ID` and validates all its bounds before encoding; whether that window is
open is native's business, and native samples only open windows. Invalid startup data
fails with the typed `StartupEnvironment` error and an invalid live sample with
`Environment`. A native apply failure or window close cancels
the observers and pending work. A JS-side stop (decode, version, heap or engine fatal)
does not cancel them: the runner stops forwarding, dropping each later sample without a
warning, because the stop itself is the reported failure. The engine closes and clears its dedicated slot on fatal, shutdown and runtime exit;
ordered node events never seal environment samples.

getEnvironment reads a frozen JS-thread cache synchronously, without a main-thread
round trip. Delivery replaces the cache even without a listener; listenEnvironment
replaces one callback, owned by the facade module. Non-functions throw `TypeError`.
The startup root's cache starts as `startup.environment`; a window root has no cache
until its first snapshot arrives. Each accepted delivery freezes the own-data snapshot,
its window and its locale before replacing that root's cache or invoking the listener. Throwing
listeners use the ordinary task exception policy; the new cache remains available. Environment is eventually current,
not ordered with presses or commits. The public dimensions facade must preserve its
window-object identity across appearance-only changes. fontScale remains 1; screen
geometry is unsupported, and JS forces its own appearance through `setColorScheme`
([App appearance](#app-appearance-host-interface-6)), never by editing a snapshot.
Hooks subscribe only callers; responsive subscriptions should sit outside stable
memoized large List boundaries.

Host interface 8 gives each window root its own environment (MW-1). `getEnvironment()`
and `getEnvironment(startup root)` read the startup root's cache, as before;
`getEnvironment(root)` reads the latest snapshot delivered for a window root and throws
an `Error` with `code` `invalid_argument` for any other value, including a window root
no snapshot has reached yet, or one the cache has forgotten. The listener receives the
snapshots of every root, each carrying its `root`, and revisions are compared per root.
The engine's lane and the JS cache each keep at most 32 roots (`MAX_ENVIRONMENT_ROOTS`,
twice `MAX_WINDOWS`), the startup root among them. Native does not tell the engine that
a window closed, so a new window root beyond that replaces another: in the lane, the
lowest window root whose sample JS already took, else the lowest; in the JS cache, the
lowest. Root IDs only grow, so the lowest is the window opened first.

The `@dekto/core` package never calls `getEnvironment(root)` with a root, so that eviction
never reaches an open window. Each open `<Window>` root keeps its own copy, which only
the environment listener fills. The copy and its listener registration start at the
commit that opens the window, before native can sample it, and the copy is dropped at
the commit that closes it; samples of a root without a copy, such as a closed window's
late ones, are ignored. Until a window's first snapshot arrives its hooks fall back to
its props and the main window ([Windows](host-apis.md#windows)). `listenEnvironment` is
registered by the first environment subscriber, as before, or by the first `<Window>`
that opens, whichever comes first; an app that never mounts a `<Window>` registers it
exactly as before.

Native launch policy owns clipboard grants and URL schemes; OTA bundles cannot grant
themselves authority. Reads remain unavailable after H7's bounded-read gate failed,
even when permission is enabled. Never call GPUI's unbounded/lossy clipboard reader.
Writes are bounded plain-text best-effort submissions. URL success attests OS acceptance
only. Unsupported backends reject unavailable. Native Edit Copy/Paste remains native,
works while JS is blocked, and never routes through these Promise APIs.

Error.code is an own enumerable data property with protocol.md's stable catalogue.
Follow Alert's own-property construction and documented rquickjs message-setter caveat.
Public async facades normalize ordinary synchronous admission throws into rejections;
raw host calls can throw. OS submissions are synchronous system calls outside render,
layout and paint; a JS Promise timeout cannot repair a hung OS call.

The engine emits `Output::ClipboardRequest { command, reply }` and
`Output::LinkRequest { command, reply }` synchronously through the existing output
sink in admission order. Sinks must use nonblocking try-submission to the same native
FIFO as commits and Alert, and call `reply.complete(Err(HostApiError::Submission))`
when it refuses the command. The reliable reply endpoint is allocated/reserved before
the sink runs; it contains owned transport state only, never JS functions. Native
adapters may alternatively use `Handle::clipboard_result` / `Handle::linking_result`.
Both surfaces validate request identity and operation kind before storing any result;
invalid replies leave the pending request untouched. Clipboard results above 1 MiB
are refused before storage. A full ordinary-event queue cannot prevent completion.
In `dekto-js` each service keeps its one admitted request in a `ReplySlot`, and the
`transport::Service` trait holds the two per-service rules. The first is who wakes JS:
`Handle::alert_result` sends the alert wake, while the clipboard and linking slots wake
JS themselves because their reply endpoints work without a `Handle`. The second is what
a bad result does: alert turns a button index past the request's buttons into the
JS-visible `invalid_button`, while clipboard and linking refuse a wrong-kind result
(and clipboard one over 1 MiB) to the native caller with `HostApiReplyError` and keep
the request pending.

Engine admission throws synchronously with the documented own enumerable Error code.
It checks acknowledgement, stop/reentrancy, family Busy, sole-root availability and
token exhaustion before inspecting request fields. Exact own keys include symbols and
nonenumerable fields. Captured intrinsics check proxy arrays and well-formed UTF-16;
a string with more UTF-16 code units than its UTF-8 byte cap is `too_large` before any
conversion (each unit needs at least one byte), so the bounded UTF-8 copy is at most
three bytes per unit; the exact byte bound and lone surrogates are checked before the
Rust-owned payload exists.
Getters execute without holding session or slot borrows. Ordinary decode failure
restores admission, while OOM follows the fatal heap policy. Tokens advance only for
admitted requests and never wrap. There is no hidden queue of service requests.

### Update status (host interface 4)

Host interface 4 is host interface 3 plus three immutable members:

```ts
getUpdates(): UpdateStatus;
listenUpdates(listener: (status: UpdateStatus) => void): void;
applyUpdate(): boolean;
```

`UpdateStatus` is `{ running: { kind, sequence, trial }, pending, check }`: `kind` is
`"embedded"` or `"stored"`, `sequence` a safe integer, `trial` a boolean, `pending` a safe
integer or `null`, and `check` one of `"none"`, `"checking"`, `"installed"`,
`"nothing_newer"` and `"failed"`. Native builds it as own data and the host freezes it and
`running`. It carries no error text, path, URL, key or store location. What each field
means, and what the runner puts in it, is the public `Updates` API
([host-apis.md](host-apis.md#updates)); `startup` is unchanged, so this needs no wire change.

The status reaches the engine through `Options::updates`, a `dekto_js::UpdateFeed` the
native launcher creates with the session's first status and keeps to post later ones
(`UpdateFeed::post`). Each sequence in a `dekto_js::UpdateStatus` is at most
`MAX_STATUS_SEQUENCE` (2^53 − 1), which `UpdateStatus::new` checks, so JS sees it exactly.
getUpdates reads a frozen JS-thread cache synchronously. The engine fills it from the feed
before the bundle runs, so a status posted before then is the initial one, not a change.
The feed keeps one newest status, independently of the event log. A post equal to the
newest is ignored; any other replaces it and wakes JS, which delivers it in a later native
turn, rotating with the other sources: the cache is replaced even without a listener, then
the listener is called with the new object. Two posts JS has not taken yet are delivered
as one change, the newer. listenUpdates replaces one callback, owned by the facade module;
a non-function throws `TypeError` and keeps the previous one. A throwing listener follows
the ordinary task exception policy. Posting never waits for JS, so no main-thread or GPUI
path waits on it. A fatal, shutdown or ended runtime closes the feed: later posts return
`Stopped` and nothing more is delivered.

applyUpdate asks native to try the pending package now and returns whether native took
the request; it never throws and takes no arguments. It reads the feed's newest status,
which may be newer than the cache, and returns `false` without asking native unless that
status names a pending package, runs no trial and has no check running, and the feed was
made with somewhere to send it (`UpdateFeed::applying`, a `dekto_js::Apply`). A feed made
with `UpdateFeed::new`, every feed under `dekto dev` and without update settings, and a
closed feed refuse. Otherwise `Apply::request(pending, check)` decides, on the JS thread:
it must not wait, and the runner's only starts a thread and moves the update store to it
(at most once per process; a second request returns `false`). The feed's lock is not held
while it is asked. What the runner then does is in
[ota.md](ota.md#applying-the-pending-package-now).

### Native modules (host interface 5)

Host interface 5 is host interface 4 plus three immutable members:

```ts
modules: readonly { name: string; version: number; functions: readonly string[] }[];
module(request: { module: string; function: string; arguments: NativeValue[] }): Promise<NativeValue>;
listenModules(listener: (event: { module: string; event: string; value: NativeValue }) => void): void;
```

`NativeValue` is `null | boolean | number | string | Uint8Array | NativeValue[] |
{ [key: string]: NativeValue }`. The members call Rust modules compiled into the runner;
`startup` and the wire are unchanged.

**Registry.** `Options::modules` is a `dekto_js::NativeModules`: empty by default, or built
by `NativeModules::new` from the runner's modules (anything implementing
`dekto_module::Module`), each paired with the `ModuleHost` its calls go to, so a host
receives only its own module's calls and never looks a module up. `new` runs
`dekto_module::check_registry`, so an invalid registry (more than `MAX_MODULES`, a module
listing more than `MAX_FUNCTIONS` (64) functions, a name that breaks the name rule, a
module or function listed twice, or a typed module whose declarations break a rule of
[Names](native-modules.md#names)) is the embedder's typed `RegistryError` before any
session exists. `new` copies each module's function list, so the registry borrows nothing
from the modules. `modules` lists them in registration order as
frozen own data: the array, each entry and each `functions` array are frozen. With the
default registry it is an empty frozen array and every call is `no_module`.

**Admission.** `module` checks, in this order and before it reads any field of the
request: acknowledged (`not_ready`), not inside a decode (`reentrant`), not stopped
(`stopped`), fewer than `MAX_PENDING_CALLS` (256) calls in flight (`busy`), and a token
left (`token_exhausted`); the same code as the other services makes the first four checks.
A call is in flight from admission until JS takes its reply. Then the request must be
an object, not a proxy, whose own keys, symbols and non-enumerable keys included, are
exactly `module`, `function` and `arguments` (`invalid_argument`). `module` and `function`
must be strings; a pair the registry lacks is `no_module`, found on the JS thread before
`arguments` is read and without submitting anything. A name is converted only when its
UTF-16 length is within `MAX_NAME_BYTES`.

**Arguments.** `arguments` must be an array whose prototype is `Array.prototype`, not a
proxy. It decodes under `dekto_module::Budget::call()`, every cap checked before
anything is allocated, into `dekto_module::Arguments`:

- `null`, booleans, finite numbers (`-0` kept) and strings pass as they are. A string is
  refused `too_large` when its UTF-16 length is over what the call's byte budget has left,
  before it is converted (each code unit needs at least one UTF-8 byte), so the copy is at
  most three bytes per unit of the budget; its exact UTF-8 length is then charged. Lone
  surrogates are `invalid_argument`.
- A `Uint8Array` gives the bytes of its view and an `ArrayBuffer` all its bytes, charged
  by length before they are copied; every other typed array, `DataView` and a detached
  buffer are `invalid_argument`.
- An array whose prototype is `Array.prototype` gives its elements `0..length`; other own
  properties are not read. A plain object (prototype `Object.prototype` or `null`) gives
  its members in own-key order; a symbol or non-enumerable own key is `invalid_argument`.
  A key over `MAX_KEY_BYTES` is `too_large`.
- `undefined`, anywhere (so an array hole too), and every other value (functions,
  symbols, BigInts, class instances, `Date`, `Map`, boxed primitives, subclassed arrays)
  are `invalid_argument`. Proxies are refused before any trap can run, at any depth.
- Elements and members are read with `[[Get]]`, as batches read theirs, so a getter runs,
  once, while the call is decoding: calling `module` from it is `reentrant`, and a getter
  that throws makes the call `invalid_argument` and leaves the session running.
- Caps are `too_large`: more than `MAX_VALUE_DEPTH` (32) nested arrays and objects (a
  scalar is depth 0 and the argument list is no level), more than `MAX_VALUE_ENTRIES`
  (65,536) arguments, elements and members together, or more than `MAX_CALL_BYTES`
  (1 MiB) of string, byte and key bytes. A cycle is refused by the depth cap.

A decode failure restores admission; memory exhaustion and interrupts keep the fatal
heap policy.

A typed module decodes these `Arguments` against its declared types inside its own
`Module::call`, on its worker, so the host treats it as any other module and nothing here
depends on types ([native-modules.md](native-modules.md#what-a-call-checks)).

**Submission.** The Promise resolvers are stored on the JS thread under the call's token,
which never wraps, and the owned `dekto_js::ModuleCall` (registered module and function
names, the `Arguments`, and a `ModuleReply`) goes to `ModuleHost::submit` of the host
registered with that module. It is called on
the JS thread and must not wait. A host that cannot take the call returns
`Err(Busy(call))` with the call it was given: JS throws `busy` and that call's reply is
never delivered. Module calls do not go through the output sink and are not ordered with
commits or other host requests.

**Replies.** A `ModuleReply` is completed once, from any thread, without waiting for JS:
`complete(Ok(value))` resolves, `complete(Err(module_error))` rejects `module_failed`, and
`crashed()` rejects `module_crashed`; dropping a reply uncompleted is `module_crashed`
too, so a lost endpoint never leaves JS waiting. `complete` checks a value against
`Budget::result()` on the completing thread; one over a cap (`MAX_RESULT_BYTES`, 16 MiB,
or depth or entries) rejects `too_large`. Completions wait in the session's own queue, at
most one per call in flight, independently of the event log, and wake JS. Each native
turn that picks module replies settles one, oldest completion first; the source comes
after the update status and before ordinary events in the rotation. The slot is released
before the Promise settles, so a reaction can call again. A result becomes own data
properties (`define_own`), so no inherited setter runs and a `__proto__` key stays an own
key; numbers keep `-0`; bytes become a `Uint8Array` copied onto the engine heap. If the
heap cannot hold a result, the session stops with `OutOfMemory` as for any exhaustion.
A fatal, a shutdown or the end of the runtime closes the queue: replies completed later,
or not yet taken, are dropped.

**Errors** carry own enumerable `message` and `code`, built like every service's
(including the rquickjs `message` setter caveat): `no_module`, `module_failed` (with an own
enumerable `reason`, the module's own error code, and the module's message, which
`ModuleError` cuts to `MAX_ERROR_MESSAGE_BYTES` on a character boundary),
`module_crashed`, and the shared `invalid_argument`, `too_large`, `busy`, `not_ready`,
`reentrant`, `stopped` and `token_exhausted`.

**Events.** A module's `call` gets a `dekto_module::Context`, and `Context::emitter()` its
`Emitter`: `Clone + Send + Sync`, bound to the module's name, usable during the call or
kept and used later from any thread. `Emitter::emit(event, value)` never blocks: it holds
a lock only to queue the event and never waits for the JS or the main thread. It checks,
in this order and on the emitting thread, before anything is queued: the event name by
the name rule (`EmitError::InvalidName`), and the value against `Budget::event()`, whose
byte cap is `MAX_EVENT_BYTES` (1 MiB), with depth and entries as for a call
(`EmitError::TooLarge`). Then the receiving session's queue may refuse it:
`EmitError::Full` while it holds `MAX_QUEUED_EVENTS` (256) events JS has not taken, or
when the event would take their total past `MAX_QUEUED_EVENT_BYTES` (8 MiB), each event
costing `Event::bytes`: its value's string, byte and key bytes plus its name's bytes (the
module's name is not counted); and `EmitError::NoSession` when no session receives events
(see the runner below) or the receiving session's runtime has stopped. A fatal or a
shutdown refuses later events at once, before its JS has ended. A refused event is
dropped; what to do then is the module's choice. The `dekto_module::EventSink` behind an
emitter is the host's (`dekto_js::Handle::module_events` gives a runtime's,
`dekto_js::ModuleEvents`); `Context::new` and `Emitter::new` let a module's own unit tests
supply one.

Events share the session's module queue with call completions, in the order they were
posted, and each native turn that picks module replies takes one entry, oldest first. So
a module that emits and then returns has its event delivered before its Promise settles.
The event caps never refuse a completion. JS receives `{ module, event, value }` as own
data, with `value` encoded exactly as a call's result is, and calls the one listener
`listenModules` set; listenModules replaces one callback, owned by the facade module, and
a non-function throws `TypeError` and keeps the previous one. An event taken while no
listener is set is dropped, so an app that never listens cannot fill the queue. A
throwing listener follows the ordinary task exception policy. A fatal, a shutdown or the
end of the runtime drops the events still queued, with the completions.

**In the runner.** `dekto_runner::main(modules)` is the runner's whole command line: the
stock binary is `dekto_runner::main(Modules::new())`, and an app's own runner registers its
modules with `Modules::new().with(module)`. The registry is checked first, before the
command line is read: an invalid one is the embedder's error, so the runner prints
`[fatal]` and the `RegistryError` on stderr and exits 1 before any window opens or any JS
runs.

- Each module gets one worker thread, `dekto-module-<name>`, with an 8 MiB stack. The
  worker owns the module and runs its calls one at a time, in the order they were
  submitted. A module that wants parallelism starts its own threads.
- `submit` puts a call in the module's own queue, which holds at most `MAX_QUEUED_CALLS`
  (32) calls waiting besides the one running; one more is `busy`. The queue's lock is held
  only to push or pop one call, so the JS thread never waits for a module.
- A call runs inside `catch_unwind`. A panic rejects that call `module_crashed`, and every
  later call to the module rejects `module_crashed` without running, because its state is
  unknown. A runner built with `panic = "abort"` loses this: a panic ends the process.
- A result is checked by its reply (`Budget::result()`) on the worker. Dropping, cloning,
  comparing and formatting a `Value` recurse to its full depth, and the stack holds that
  easily for a value at `MAX_VALUE_DEPTH`. A module that builds a value nested far deeper
  (tens of thousands of levels) can overflow it, which aborts the process: that is the
  module's bug.
- Modules live for the whole process. Every session, across `dekto dev` reloads and
  update replacements, calls the same workers, and a reply for a session that has ended
  is dropped.
- Every module's emitter sends to one target: the session that has the window while its
  JS runs. The target changes in one place, once a session has taken over the window and
  started, and once the running session has ended at quit. So an emitter a module keeps
  follows each replacement: an emit that starts after a replacement reaches the new
  session, and the events still queued for the replaced one are dropped with its queue. A
  session the window refuses never takes the window over, so the running one keeps the
  events; a rejected trial's rollback is an ordinary replacement. Before the first
  session, between a replacement's closing of the old session and the start of the new
  one, after an engine that could not start, after the running session's JS has stopped,
  and after quit, emits are `NoSession`.
- On quit, once the running session's JS thread has been joined, the queues close. Calls
  not yet taken reject `module_crashed` (for a session that has ended they are dropped),
  later calls are `busy`, and idle workers drop their module and end. The quit waits for
  the workers at most 200 ms, the time GPUI gives its own quit handlers. A worker still
  inside a call is left to end with the process, and its module is not dropped.
- `--version --json` and the dev `hello` line state the registry as `modules`, an object
  `{ "<name>": <version> }` in registration order, `{}` for the stock runner.
  `--version --json` alone then states `launch`, the `launch.json` keys the runner reads
  ([packaging.md](packaging.md#what-it-reads)); `hello` does not.
- The runner's update trust holds the registry's versions (`Trust::modules`), so an update
  package whose signed manifest needs a module this runner lacks, or has at an older
  version, never runs ([ota.md](ota.md#the-manifest), format 2): the embedded package is a
  `[fatal]` startup error, a stored one is dropped, and the update source's is not
  installed. A module registered at version 0 serves no package (every minimum is at
  least 1).

### App appearance (host interface 6)

Host interface 6 is host interface 5 plus one immutable member:

```ts
setColorScheme(scheme: "light" | "dark" | "unspecified"): void;
```

`"light"` and `"dark"` force the app's appearance and `"unspecified"` follows the system
again, React Native's names. Anything else, a string over 11 UTF-16 code units checked
before it is converted, a non-string (no `toString`, getter or proxy trap runs) and a
missing argument included, throws a `TypeError` whose message names the three names and
not the value; nothing is sent. Otherwise it returns `undefined` at once and never
throws. It needs no acknowledgement, so a bundle may call it before its first commit.
It sends nothing once the session has stopped, and nothing when the scheme equals the
one this session sent last; a session starts as `"unspecified"`, so its first
`"unspecified"` sends nothing either. Calls are not rate limited: each one that sends
emits one owned `Output::ColorScheme(Option<dekto_core::ColorScheme>)` (`None` for
`"unspecified"`) through the output sink, synchronously on the JS thread, and no reply
comes back.

The runner passes it on to `dekto_gpui::Handle::set_color_scheme` unless the session
failed (a failed session's frozen frame keeps its appearance). That never waits: each
session has a lane of its own, one atomic newest request and a one-slot wake, so requests
the main thread has not taken yet coalesce to the newest, a full commit queue cannot
refuse one, and they are not ordered with commits. The main thread forces the appearance
app-wide (GPUI's `App::set_window_appearance`: `NSApplication.appearance` on macOS, so the
window's chrome, sheets and native controls follow) and re-resolves what the renderer
reads per appearance, as a system switch does ([appearance](gpui/components/appearance.md#the-apps-own-appearance)).
A request equal to what is forced changes nothing.

`startup.environment`, `getEnvironment` and the environment listener report the
effective appearance, so JS sees a forced scheme like a system switch: in a later
environment snapshot, after the usual 100 ms sample interval, never synchronously from
`setColorScheme`. While a scheme is forced, system switches change nothing.

The override is the session's. A session that starts in the window (a `dekto dev` reload, an
update replacement) is told the system's look in its startup environment, so its first render
sees the system's scheme, until it calls `setColorScheme` itself. The window keeps what the
session before forced for as long as it shows that session's last frame, and changes to what
the new one has asked for by then, or to the system's look, with the new session's first
frame. A bundle that forces its look before its first commit therefore never shows another
one. A replacement the window refuses changes nothing. Requests of a replaced session do nothing. The wire is unchanged.

### Key-value storage (host interface 7)

Host interface 7 is host interface 6 plus one immutable member, `storage`, which reads
and changes the app's key-value storage, and the web globals
([Web globals](#web-globals-host-interface-7)). A
runner older than 7 has no `storage` member: the `@dekto/core` facade (`Storage`,
`AsyncStorage`) feature-detects it and throws `unavailable` when it is missing.

```ts
storage(request: StorageRequest): (string | null)[] | string[] | boolean | undefined;
```

| Request (exactly these own keys)                  | Returns                                             |
| ------------------------------------------------- | --------------------------------------------------- |
| `{ op: "get", keys: string[] }`                   | each key's value or `null`, in the order asked      |
| `{ op: "set", keys: string[], values: string[] }` | `undefined`; a key named twice keeps its last value |
| `{ op: "remove", keys: string[] }`                | `undefined`; a missing key is no error              |
| `{ op: "clear" }`                                 | `undefined`                                         |
| `{ op: "keys" }`                                  | every key, in code point order                      |
| `{ op: "persistent" }`                            | whether changes reach the disk, asked anew          |

Every call is synchronous and has taken effect for every later call, in any session of
the process, when it returns. The store is the process-wide `dekto_storage::Storage`
handle the runner passes in `dekto_js::Options::storage`
(`Options::memory_storage()` is a new memory-only one); the JS thread never does file
I/O and never waits for another thread, only for the store's lock, which no thread holds
while it does I/O or runs JS.

**Admission** needs no acknowledgement and no root, so a bundle may read before its
first render. A call is refused `reentrant` while a request (any service's, or an
acknowledgement) is being decoded, so a getter cannot call it, and `stopped` once the
session has stopped or its interrupt is raised. Nothing else is checked before the
request is read.

**Decoding** follows the services' rules. A proxy, an array, a function or a primitive is
refused before any trap or getter runs. The own keys, symbols and non-enumerable keys
included, must be exactly those of one row above. `keys` and `values` are genuine arrays
whose prototype is the captured `Array.prototype`, never proxies, with equal lengths for
`set`. Each array's length is read once, and each member and element once with
`[[Get]]`, in order (`op`, `keys`, `values`, then the elements of `keys` and then of
`values`), so a getter runs once, before the store's lock is taken. A list longer than
`MAX_ENTRIES` (65,536, the most keys a store holds) is `too_large` before any element is
read: a hole reads through the prototype chain, where a bundle could answer every index
with `""`, which charges no bytes. A hole or an element a getter removed that reads as
`undefined` is refused. Every key and value must be a well-formed string. Each string's
UTF-16 length is checked against what is left of the call's `MAX_CALL_BYTES` (8 MiB of
keys and values together), and a key's also against `MAX_KEY_BYTES` (1 KiB), before it
is converted; its exact UTF-8 length is checked after.
A string over its limit is `too_large`, and no later member or element is read.

**Applying** takes the store's lock once. Under it the session's interrupt is checked
again, so once a replaced session's interrupt is raised none of its calls applies after
a call of the session that replaced it. `dekto-storage` then checks the whole call (key
and call limits, a `get` counting the values it would copy) and applies all of it or
none. `set` checks the store's limits (`MAX_STORE_BYTES` and `MAX_ENTRIES`) on the
result and refuses `storage_full` past them. An answer is built after the lock is
released, as new arrays of own data properties (`define_own`), so no inherited setter
runs. If the heap cannot hold it, the session stops with `OutOfMemory`, as for a
module's result; a call that changed the store returns `undefined` and allocates nothing.

**Errors** carry own enumerable `message` and `code`, built like every service's
(including the rquickjs `message` setter caveat): `invalid_argument` (a malformed
request, a lone surrogate, unequal `keys` and `values`, or a getter that threw, whose own
exception is discarded), `too_large`, `storage_full` (defined in `dekto-js`, as the module
codes are), `reentrant` and `stopped`. A refused call changed nothing. Messages never
name a key or value. An engine failure while decoding (heap exhaustion, an interrupt)
keeps unwinding; heap exhaustion stops the session. Storage that cannot persist is not an
error: `persistent` is `false` and every call works in memory. The wire is unchanged:
storage emits no output, op or event.

The runner passes the process's one store to every session; where it lives and how it
reaches the disk is [storage.md](storage.md).

### Dialogs (host interface 9)

Host interface 9 is host interface 8 plus one immutable member, `dialog`, which shows an
open or save panel (DLG-1). Host interface 9 is shared by open and save dialogs, file
access and notifications: the members those features add land under the same number, so
version 9 also has `notifications` and `listenNotifications`
([Notifications](#notifications-host-interface-9)) and `files`
([Files](#files-host-interface-9)).
A runner older than 9 has no `dialog` member, so the `@dekto/core` facade feature-detects it
and rejects `unavailable` when it is missing.

```ts
dialog(request: OpenRequest): Promise<PickedFile[] | null>;
dialog(request: SaveRequest): Promise<SaveTarget | null>;
```

| Request (exactly these own keys; `?` marks an optional one)                                                                             | Resolves                                           |
| --------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------- |
| `{ root, op: "open", files: boolean, folders: boolean, multiple: boolean, types: string[], message?, buttonLabel?, writable: boolean }` | the picks in the panel's order, or `null` (cancel) |
| `{ root, op: "save", defaultName?, types: string[], message?, buttonLabel? }`                                                           | where to save, or `null` (cancel)                  |

A pick is `{ handle, name, kind, path }` with `kind` `"file"` or `"directory"`; a save
target is `{ handle, name, path }`. `handle` is a nonzero session file handle, the
dropped-file handle space; `name` is the basename, with invalid UTF-8 shown as U+FFFD;
`path` is `null` unless native grants `reveal_picked_paths`. Every field is an own data
property, so no inherited setter runs. A save target names where to save and writes
nothing.

**Admission** throws synchronously, with the services' own enumerable `code`, before any
member of the request is read: `not_ready` before `acknowledge`, `reentrant` while a
request (any service's, or an acknowledgement) is being decoded, `stopped` once the
session has stopped or its interrupt is raised, `busy` while a dialog is in flight (from
admission until JS takes its result, as for Alert) and `token_exhausted` when the
session's dialog identities are used up. There is no queue: a second dialog is refused,
not held.

**Decoding** follows the services' rules, as storage does. A proxy, an array, a function
or a primitive (a missing request included) is `invalid_argument` before any trap or
getter runs. The own keys, symbols and non-enumerable keys included, must be exactly
those of one row: an unknown key, a missing required one, a key of the other op, or an
optional key whose value is `undefined` is `invalid_argument`. Members are read once with
`[[Get]]`, `root` and `op` first and then in the order of the row, so a getter runs once;
one that throws makes the request `invalid_argument` and its own exception is discarded.
`root` is any integer below `FIRST_NODE_ID` (65,536), the startup root or a `<Window>`
root, and anything else is `invalid_root`; whether that window is open is native's
question. The four flags are booleans, and `files` and `folders` cannot both be false.
`types` is a genuine array with the captured `Array.prototype`, never a proxy; past 64
entries (`MAX_DIALOG_TYPES`) it is `too_large` before any element is read, and a hole
reads as `undefined`, which is refused. Each type is a file extension of 1 to 32 ASCII
bytes matching `[A-Za-z0-9][A-Za-z0-9_+-]*`: no dot, so `".png"` is `invalid_argument`.
`message` is at most 4,096 bytes without NUL, `buttonLabel` 1 to 256 bytes without CR, LF
or NUL, and `defaultName` 1 to 255 bytes, not starting with `.` and without `/` or NUL.
Every string must be well formed; its UTF-16 length is checked against its cap before it
is converted, and its exact UTF-8 length after. Over a cap is `too_large`, any other
rule `invalid_argument`. These are `dekto_core::files`' limits and
`DialogRequest::validate`'s rules. A refused request reserves nothing, and the session
goes on; heap exhaustion while decoding stops it, as for every service.

**Submission.** An admitted request reserves the dialog reply and its Promise resolvers,
then the engine emits `Output::DialogRequest { command, reply }` through the output sink,
synchronously, in admission order. `command` is a `DialogCommand { id, request }`: a
native identity that never reaches JS and never wraps, and the validated
`dekto_core::files::DialogRequest`. The sink try-submits it to the native FIFO shared with
commits, alerts, clipboard and linking, so the panel shows after every earlier commit
applied, and completes `reply` with `Err(HostApiError::Submission)` when the FIFO refuses
it. `reply` (`DialogReply`) completes without a `Handle` and wakes JS itself; it holds
owned transport state only. It refuses a stale or second completion (`Token`), an answer
of the other panel (`Kind`), and more picks than the request allows (one without
`multiple`, else 256, `MAX_PICKED_FILES`) or picks over 256 KiB of names and paths
(`TooLarge`), and the request stays pending.

**Settlement** happens in a later native turn, after the current task and its microtasks.
The dialog slot is released before the Promise settles, so a reaction can open the next
dialog. A service error rejects with an `Error` whose `message` and `code` are own
enumerable data properties, built as every service's (the rquickjs `message` setter
caveat included): `submission`, `unavailable`, `busy` (another native sheet is up),
`window_closed` (the window closed, or the app quit, while the panel was up),
`permission_denied` (the packager turned `file_dialogs` off), `invalid_root` and the
other catalogue codes. Fatal, shutdown and heap exhaustion clear the resolvers and any
reply waiting for JS without running JS, as for the other services.

The `dekto-runner` session hands `command.request` to `dekto_gpui::Handle::dialog` with
the session's failure flag and completes `reply` once, with native's answer: the panel's
result, or the reason none was shown (`docs/gpui/components/file-dialog.md`, "Checks
before a panel"). A failed session's request completes `stopped` at once and never
reaches the window; one queued before its session failed completes `stopped` natively,
and a session still waiting for its first commit is not shown for it. On macOS the panel
is AppKit's, as a sheet on the window that draws the request's root; on other platforms,
and on a window without an AppKit view, a request native lets through completes
`unavailable`. A runner that shows no panel completes every request `unavailable` at
once. Each runner session brings its own file handle table to
its window (`dekto_gpui::Session::files`), which its picks are admitted to. The wire is
unchanged: a dialog emits no batch, op or event.

### Notifications (host interface 9)

Host interface 9 also has two immutable members for system notifications (NTF-1). A
runner older than 9 has neither, so the `@dekto/core` facade feature-detects them.

```ts
notifications(request:
  | { op: "listen" }
  | { op: "get_permission" }
  | { op: "request_permission" }
  | { op: "post"; title: string; subtitle?: string; body?: string; id?: string; data?: string; sound?: boolean }
): Promise<undefined | NotificationPermission | string>;
listenNotifications(listener: (response: { id: string; data: string | null }) => void): void;
```

`listen` installs native's notification centre, so clicks reach this process, and
resolves `undefined`, also where notifications are unavailable. `get_permission` resolves
the permission's name (`dekto_core::NotificationPermission`): `"granted"`, `"denied"`,
`"undetermined"`, or `"unavailable"` where notifications cannot work. `request_permission`
resolves the permission the request left, and rejects `unavailable` where notifications
cannot work, as a post does. A post resolves the id the system accepted it under: the
request's `id`, or one native made. Notifications are app-wide, so a request names no
root.

**Admission** throws synchronously, with the services' own enumerable `code`, before any
member of the request is read: `not_ready` before `acknowledge`, `reentrant` while a
request (any service's, or an acknowledgement) is being decoded, `stopped` once the
session has stopped or its interrupt is raised, `busy` while
`MAX_PENDING_NOTIFICATION_REQUESTS` (8) calls are in flight, and `token_exhausted` when the
session's call tokens, which never wrap, are used up. A call is in flight from admission
until JS takes its reply, so a completion still waiting for JS holds its slot.

**Decoding** follows the services' rules, as dialogs do. A proxy, an array, a function or
a primitive (a missing request included) is `invalid_argument` before any trap or getter
runs. The own keys, symbols and non-enumerable keys included, must be exactly those of
one op: `op` alone for `listen`, `get_permission` and `request_permission`; `op` and
`title`, with optional `subtitle`, `body`, `id`, `data` and `sound`, for `post`. An
unknown key, a missing `title`, a post key on another op, or an optional key whose value
is `undefined` is `invalid_argument`. Members are read once with `[[Get]]`, `op` first and
then `title`, `subtitle`, `body`, `id`, `data`, `sound`, so a getter runs once; one that
throws makes the request `invalid_argument` and its own exception is discarded. `op` is
one of the four names. The texts are strings and `sound` a boolean (absent is `false`).
Every string must be well formed; its UTF-16 length is checked against its field's cap
before it is converted, and its exact UTF-8 length after. The caps and rules are
`dekto_core::NotificationField`'s: `title` 1 to 1,024 bytes and `subtitle` at most 1,024
bytes, both without a C0 control; `body` at most 4,096 bytes, without a C0 control other
than line feed and tab; `id` 1 to 256 bytes without a C0 control; `data` at most 4,096
bytes without NUL. Over a cap is `too_large`, any other rule `invalid_argument`. A refused
request reserves nothing and the session goes on; heap exhaustion while decoding stops
it, as for every service.

**Submission.** An admitted call stores its Promise resolvers under its token, then the
engine emits `Output::NotificationRequest { command, reply }` through the output sink,
synchronously, in admission order. `command` is the validated
`dekto_core::NotificationCommand`. `reply` (`dekto_js::NotificationReply`) is an owned
endpoint any thread completes once, without waiting for JS, and which wakes JS itself.
`complete` checks the result against the call's op (`NotificationResult::validate`): a
result of another op (`Kind`) or a posted id over 256 bytes (`TooLarge`) is returned to
the completer as a `HostApiReplyError`, and JS sees the call rejected
`notification_failed`. A reply dropped uncompleted rejects `notification_failed` too, so a
lost endpoint never leaves JS waiting or holds a slot for good. Rate limits and the
native policy are checked natively, when the command runs, never at admission.

**Settlement** happens in a later native turn, after the current task and its microtasks,
in the order replies were completed. A call's resolvers are released before its Promise
settles, so a reaction can call again. A service error rejects with an `Error` whose
`message` and `code` are own enumerable data properties, built as every service's (the
rquickjs `message` setter caveat included): `unavailable` (no notification centre here, or
the native policy is off), `not_allowed` (a post without permission, or the system's own
refusal), `notification_failed` (another system failure), `rate_limited`, `submission`
and the other catalogue codes.

**Clicks.** `dekto_js::Handle::notification_responses` gives a runtime's
`NotificationResponses`, through which native posts each click as a bounded
`dekto_core::NotificationResponse`. `post` never waits for JS: it holds the queue's lock
only to check the cap and push, then wakes JS. It refuses with
`NotificationResponseError::Full` while the session holds
`MAX_QUEUED_NOTIFICATION_RESPONSES` (16) clicks JS has not taken, and with `NoSession`
once the runtime has stopped (a fatal, a shutdown or the end of its run); a refused click
is dropped. Each native turn that picks notification clicks takes one, oldest first, and
JS calls the one listener `listenNotifications` set with `{ id, data }` as own data,
`data` `null` when the notification carried none. `listenNotifications` replaces one
callback, owned by the facade module, and a non-function throws `TypeError` and keeps the
previous one. A click taken while no listener is set is dropped, so an app that never
listens cannot fill the queue. A throwing listener follows the ordinary task exception
policy.

Fatal, shutdown and heap exhaustion clear the resolvers and close both queues without
running JS: replies completed later, or not yet taken, and queued clicks are dropped.

The `@dekto/core` facade owns `listenNotifications`, since it replaces a single callback, and
sends `{ op: "listen" }` once per session when the first click listener is added, again
only after a refusal other than `unavailable`. It never sends a post key whose value is
`undefined`, and the request it builds has only own enumerable data properties.

The `dekto-runner` session forwards each call to `dekto_gpui::Handle::notification` with
the session's failure flag, behind earlier commits, as clipboard work goes, and
completes `reply` once with native's answer (the order native runs a call in is in
`docs/gpui/components/notifications.md`, "Running a call"). A call of a session that has
failed completes `stopped` at once and reaches nothing native, so it neither installs the
process's centre nor takes a token. Native's centre is the process's, not a session's:
the first call of any session installs it, its rate buckets are shared by every session,
and a reload or an update apply refills nothing. The runner fills the window's
`dekto_gpui::Options::notification_responses` once per process and routes clicks as it
routes native modules' events ([Native modules](#native-modules-host-interface-5)): to the
session whose JS runs, so a click on a notification an earlier session posted (before a
`dekto dev` reload, an update apply or a trial rollback) reaches the session running when
it is clicked, never an ended one, and with no session running it is dropped. The first
answer of a process that says notifications are unavailable (`get_permission` resolving
`"unavailable"`, or a call rejecting `unavailable`) prints one line on stderr, once per
process:

```text
[notifications] notifications are unavailable: this runner is not inside a .app with a bundle identifier; they work in a packaged app (dekto package), and under dekto dev when package.json sets "dekto".app
```

`listen` resolves either way, so it alone prints nothing. A bare runner
(`dekto-runner bundle.js`, a test) is never inside a `.app`; a packaged app is, and so is
the runner `dekto dev` starts through its dev app for an app with `"dekto".app`
([dev.md](dev.md#notifications-under-dekto-dev)). With `--dev` the runner sets
`dekto_gpui::Options::remove_delivered_notifications_at_quit`. The wire is unchanged: a
notification emits no batch, op or event.

### Files (host interface 9)

Host interface 9 also has one immutable member, `files`, which reads and replaces the
files a session's handles name, and lists the folders they name (DLG-1): picks from an
open panel, save targets, dropped files and listed entries. A runner older than 9 has no
`files` member, so the `@dekto/core` facade feature-detects it.

```ts
files(request:
  | { op: "read"; handle: number; text: boolean }
  | { op: "write"; handle: number; text: string }
  | { op: "write"; handle: number; bytes: Uint8Array }
  | { op: "list"; handle: number }
): Promise<string | Uint8Array | undefined | Listing>;

interface Listing {
  entries: { handle: number; name: string; kind: "file" | "directory"; path: string | null }[];
  total: number;
}
```

A read with `text: true` resolves the whole file as a string, decoded as strict UTF-8;
with `text: false` it resolves a `Uint8Array` whose bytes are a copy on the engine heap,
so the heap limit bounds what JS keeps. A write replaces the whole file and resolves
`undefined`. A list resolves one level of a folder: `entries` holds at most
`MAX_LIST_ENTRIES` (1,024) of its regular files and folders, those whose names come
first in byte order, in that order, shaped as an open pick's entries are (`name` shows
invalid UTF-8 as U+FFFD; `path` is `null` unless the window grants
`reveal_picked_paths`). `total` counts every regular file and folder the folder holds,
listed or not, so `total > entries.length` says the listing was cut. Hidden (dot)
entries are included; symlinks and special files are left out and not counted. Each
entry gets a new handle, all of them one group of the handle table: a file reads, a
folder lists, and both write when the listed folder was picked writable. Every field is
own enumerable data.

**Admission** throws synchronously, with the services' own enumerable `code`, before any
member of the request is read: `not_ready` before `acknowledge`, `reentrant` while a
request (any service's, or an acknowledgement) is being decoded, `stopped` once the
session has stopped or its interrupt is raised, `busy` while `MAX_FILE_CALLS` (8) calls
are in flight, `unavailable` when the runner gave the engine no file host
(`dekto_js::Options::files`), and `token_exhausted` when the session's call tokens, which
never wrap, are used up. A call is in flight from admission until JS takes its result, so
a completion still waiting for JS holds its slot.

**Decoding** follows the services' rules, as notifications do. A proxy, an array, a
function or a primitive (a missing request included) is `invalid_argument` before any
trap or getter runs. The own keys, symbols and non-enumerable keys included, must be
exactly `op`, `handle` and `text`, or exactly `op`, `handle` and `bytes`, or exactly `op`
and `handle`, checked before any member is read: an unknown key, a missing one, or
`text` beside `bytes` is `invalid_argument`. Members are read once with `[[Get]]`, `op`,
then `handle`, then `text` or `bytes`, so a getter runs once; one that throws makes the
request `invalid_argument` and its own exception is discarded. `op` is `"read"`,
`"write"` or `"list"`: a read takes `text`, never `bytes`, a write takes one of them,
and a list takes neither. `handle` is an integral number from 1 to 2^32 - 1;
whether it names a live handle is native's question. A read's `text` is a boolean. A
written `text` is a well-formed string whose UTF-16 length is checked against
`MAX_FILE_WRITE_BYTES` (16 MiB) before it is converted, and its exact UTF-8 length after.
A written `bytes` is a `Uint8Array`, never a proxy, an `ArrayBuffer` or another typed
array; past `MAX_FILE_WRITE_BYTES` it is `too_large` before its bytes are copied, and
the bytes it views when the call is made are copied once, so a later change to the array
does not reach the file. Over a cap is `too_large`, any other rule `invalid_argument`. A
refused request reserves nothing and the session goes on; heap exhaustion while decoding
stops it, as for every service.

**Submission.** An admitted call stores its Promise resolvers under its token and hands
the validated `dekto_core::files::FileRequest` to the session's `dekto_js::FileHost`,
which returns at once and never runs JS. With the request goes a `dekto_js::FileReply`,
an owned endpoint any thread completes once, without waiting for JS, and which wakes JS
itself. A host that holds `MAX_FILE_CALLS` of the session's calls already hands the
reply back, and the call throws `busy` holding nothing. `complete` checks the result
against the call's operation (`FileResult::validate`): a result of another kind (`Kind`),
a read over `MAX_FILE_READ_BYTES`, or a listing over `MAX_LIST_ENTRIES` or
`MAX_PICK_BYTES` or whose `total` counts fewer than its entries (`TooLarge`) is returned
to the completer as a `HostApiReplyError`, and JS sees the call rejected `io_failed`. A
reply dropped uncompleted rejects `io_failed` too, so a lost endpoint never leaves JS
waiting or holds a slot for good.

**Settlement** happens in a later native turn, after the current task and its microtasks,
in the order replies were completed. A call's resolvers are released before its Promise
settles, so a reaction can call again. A service error rejects with an `Error` whose
`message` and `code` are own enumerable data properties, built as every service's (the
rquickjs `message` setter caveat included): `not_found` (an unknown or evicted handle, or
a file or folder that is gone), `permission_denied` (the handle's rights do not allow the
call), `not_a_file` (a read or write of a folder or special file, a symlink at a write's
name, a list of a file, or a folder replaced by a file or special file), `too_large` (a
file over `MAX_FILE_READ_BYTES`, 16 MiB), `invalid_utf8` (a text read of bytes that are
not UTF-8), `io_failed` (any other OS error; its message names the error kind, such as
`host API: io_failed (permission denied)`, never the path), `stopped`, `unavailable` and
the other catalogue codes. Fatal, shutdown and heap exhaustion clear the resolvers and
close the completion queue without running JS: replies completed later, or not yet
taken, are dropped.

The `dekto-runner` process runs every call on one worker thread, started with the first
call any session makes, so no file I/O runs on the JS or main thread (invariant 1). Its
queue holds at most `MAX_FILE_CALLS` calls per session. The worker resolves a handle in
the session's handle table, holding the table's lock only to copy the path and check the
right, never across I/O. A read follows the path to its target and opens it as a regular
file, refuses it `too_large` by the size its metadata gives before reading anything, and
bounds the read itself, so a file that grows meanwhile is refused too. A write replaces
the file atomically in its canonical folder (`dekto_fs::replace_at`): the file's own
name is never followed, for a writable pick as for a save target, and a failed write
leaves the old file. Once the new content has taken the name, the write is recorded, so
a save target becomes readable; a failed flush of the folder after the rename rejects
`io_failed` and is still recorded. A list follows the folder's path to its target, opens
it as a directory without following a symlink or blocking on a FIFO, and reads it with
`dekto_fs::list_first`, which holds at most `MAX_LIST_ENTRIES` entries at a time however
large the folder, although it reads the whole folder to count `total`. Each entry's path
is built from its name's own bytes below the canonical folder. The entries are then
admitted under the table's write lock, which checks the folder's handle again, so a
folder evicted while it was read is `not_found` and admits nothing; past
`MAX_FILE_HANDLES` the oldest groups go whole, and that can be the listed folder's own
pick. The listing's paths are revealed when the window's `HostApiPolicy` grants
`reveal_picked_paths`, which the runner copies from the window's options. A replaced
session's queued calls complete `stopped`, and at quit the worker stops: queued and later
calls complete `stopped`, and a call still running is given one second
(`FILES_STOP_WAIT`) before the process ends without it. On a platform without file
access the runner completes every call on a live handle `unavailable`. The wire is
unchanged: a file call emits no batch, op or event.

### Quit requests (host interface 10)

Host interface 10 is host interface 9 plus one immutable member, `quitRequests`, with which
the app is asked before the person's quit ([QUIT-2](decisions/QUIT-2.md)), and the
[stream globals](#globals-that-load-on-first-use-host-interface-10). A runner older than 10
has no such member and never asks.

```ts
quitRequests(listener: (() => unknown) | null): void;
```

The app has at most one listener. A call replaces the one before it, and `null` takes it
away; anything else throws a `TypeError` and changes nothing. The call needs no
acknowledgement and emits no batch, op or event.

**The answer.** Native calls the listener with no arguments, in a task of its own, and
awaits what it returns, a thenable included. `true` quits and anything else, a truthy value
included, keeps the app open. A listener that throws or whose promise rejects keeps it open
too, and the error is reported as an unhandled rejection, which does not end the session. A
promise that never settles answers nothing: the app has all the time it wants, until the
person asks again and Dekto's own alert offers to quit anyway. What JS does meanwhile is
ordinary work: the listener can show an alert, store, fetch and commit.

- **Nothing to answer with.** A bundle can only return a decision. The prelude hands it to a
  native function made for that one question, whose first call counts. It is on neither
  `globalThis` nor `__dekto`, and no stack trace names it, so a bundle that calls every
  function it can reach still answers only what its listener was asked.
- **Which listener.** The one set when JS takes the question answers it, whatever the app
  sets later. If the app has none by then, the answer is `true`: nothing is in the way.
- **The flag.** Native asks only while the app has a listener
  (`Output::QuitRequests`). It hears of a new listener at once, and that the app has none
  only once the task and its microtasks have ended. So replacing a listener, or taking it
  away and setting the next within a task, never looks like having none, and any number of
  changes in one task is told at most twice.
- **Taking the question.** It waits in a slot of its own (`dekto_js::QuitRequests`), which
  no queue of other work holds up and which never waits for JS. Asking, taking it back
  (`withdraw`) and JS taking it share one short lock, so a question is delivered or taken
  back, never both; after `withdraw` returned true JS never sees it.
- **After the sheets.** JS takes the question only when no result of an alert or of an open
  or save panel waits for it. Native ends the sheet that is up before it asks, so the
  listener finds that result settled, and its own alert is not refused as `busy`.
- **The end.** When the session stops (a rejected or malformed commit, heap exhaustion, an
  engine failure) the waiting question is dropped, the flag goes to "none" before the app's
  `fatal` handler runs, and no answer is sent any more. A shutdown drops the question too.
  `withdraw` returns true from then on, also for a question JS had taken.

In the runner a session that failed, for whatever reason, counts as one without a
listener, also when its engine goes on and sets another. `Output::QuitAnswer` is passed on
all the same: native drops every answer but the first to the question that is open.

## Heap exhaustion

When the engine heap reaches `Limits::memory_bytes`, the session stops with
`StopReason::OutOfMemory { limit_bytes }` and no further JS runs. `fatal` is not
called: running it would need the heap that just ran out. The last applied native
tree stays on screen and the runner logs `[fatal] JS stopped: JS heap exhausted (out of memory)`.
Without `--development`, the report also suggests that flag for development bundles.

When `caught` receives one of the engine's out-of-memory values and that stops the
session, native logs the failure itself, at error level, before any JS runs again:

- `null` as `Dekto React error: out of memory (JS heap exhausted; engine threw null)`,
  rather than an unexplained `error null`;
- `InternalError: out of memory` as `Dekto React error ` followed by the error's name,
  message and stack (no React component stack).

The line is logged once: a later `caught` of the same failure logs nothing. A
deliberate thrown `null` has the same interpretation.

Once heap exhaustion has stopped the session, console output from JS is dropped. The
stop raises the engine interrupt, which QuickJS polls once every 10,000 checks, so
whether a line written after the stop reached native would otherwise depend on where
that poll falls. Logging natively needs no JS allocation, so the line survives a heap
that cannot allocate the console's arguments.

When the session had already stopped for another reason (for example an apply failure,
while the fatal handler runs), `caught` changes nothing and logs nothing, and the
console keeps working; the renderer's own log line for the value is then the one that
appears. When heap exhaustion was already detected earlier in the same entry (for
example by a getter that ran out of memory while `commit` decoded), `caught` logs
nothing and the renderer's line is dropped with all other console output; the runner's
fatal line reports the stop.

- QuickJS signals a refused allocation by throwing `InternalError: out of memory`, or
  `null` when it cannot even allocate that error. Native treats either value as heap
  exhaustion wherever it sees one: an exception that escapes a task or a microtask, an
  unhandled rejection, a getter that fails while `commit` decodes, and every value
  passed to `caught`.
- A bundle must therefore not throw or reject with `null`: an uncaught `null` is
  indistinguishable from the engine's signal and stops the session. Errors of any other
  kind, including an `Error` whose message is "out of memory", keep their ordinary
  reporting.
- React catches render failures itself, so the renderer passes each error React reports
  to `caught` before logging it. Exhaustion interrupts the engine: a bundle that
  swallowed the failure runs only until QuickJS next checks for interrupts, and the
  resulting interrupt is not reported as an exception.
- In development bundles the renderer hands an uncaught React error to `caught` at once and
  throws it again from an immediate instead of logging it, so native reports it once, as an
  ordinary exception: a fresh `Error` with the original's name and message (none but a
  message for a value that is no `Error`) whose stack is the original's, a `component stack:`
  line and React's component stack. If the session stops before that task runs, the bundle's
  `fatal` handler logs the error. Errors a boundary catches or React recovers from, `null`
  and stopped sessions are not thrown again.
- In production bundles the renderer hands an uncaught React error to `caught` and logs it
  (`Dekto React error`, the value and React's component stack) at once, then throws the
  value itself again, as it is, from an immediate, so native reports it as an ordinary
  exception and the session fails as for any other: React has already unmounted the root,
  and a session that went on would show an empty window. The error is printed twice (the
  console line, then the exception), so a session that stops before that task runs has still
  logged it. Errors a boundary catches or React recovers from, and `null`, are only logged.
- A bundle that keeps running on a full heap without letting a failure reach native
  (it catches failures and never hands them to `caught`, QuickJS absorbs them, or
  React retries its own error handling) is stopped by a watchdog. QuickJS checks for
  interrupts once every 10,000 calls and backward jumps. At each check native asks
  the engine allocator for one reserve of headroom (the reserve size below) and frees
  it at once. When that is refused at 16 checks within one native turn or one
  microtask drain, native stops JS and reports `OutOfMemory`, as for any other
  exhaustion. The count starts again before every turn and every drain, and checks
  that find headroom neither add to it nor clear it. So a turn that touches the limit,
  frees memory and finishes is not stopped, while one that spends 160,000 checks with
  less than one reserve free is, even if it was not allocating.
- Retries spread over many short entries are stopped too. An entry (a native turn,
  the initial script, or a microtask drain together with the rejection reports after
  it) is _starved_ when at least one of its checks was refused and, once it returns,
  the heap still cannot hold one reserve: native asks by allocating a string of the
  reserve's size from an idle engine and freeing it. Native stops JS and reports
  `OutOfMemory` at the end of the 16th starved entry in a row. Any entry that ends
  with a reserve free closes the run, even one the 10,000-check interval never
  visited; entries without a refused check that end full neither extend nor close
  it. Native probes at an entry's end only while a run is open or the entry was
  refused, so entries of an app with headroom cost nothing.
- So a run that stops a session holds at least 16 refused checks, 160,000 checks
  spent with less than one reserve free, and during it no entry finished with one
  reserve free. A legitimate app near its limit is stopped only if it does exactly
  that: in 16 consecutive refused entries it never frees back to one reserve
  (64 KiB at most). Such an app could not make progress anyway: for 16 entries it
  worked in less than one reserve, so anything larger it allocates fails, and it
  freed nothing back. An app that touches the limit, frees memory and finishes its
  entry ends the run there.
- Not detected: a bundle that frees at least one reserve at the end of some entry and
  then refills the heap, forever. Each such entry is indistinguishable from an app
  that recovered; the JS thread keeps cycling through entries, so events are still
  delivered between them.
- Stopping always works. QuickJS stops JS by throwing an uncatchable
  `InternalError: interrupted` that it must allocate; on a full heap it would throw a
  catchable `null` instead, which a loop that swallows exceptions survives forever.
  Native therefore holds back up to 64 KiB of `Limits::memory_bytes` (at most a
  sixteenth) as one engine string and frees it inside the interrupt handler just
  before the engine allocates that error. The stop flag stays raised, so every later
  interrupt check unwinds again. `Handle::shutdown` and the last `Handle` drop return
  once the interrupted JS has unwound, whatever the heap holds.
- When a native stop interrupts running JS, native allocates twice the reserve to
  check the headroom left after unwinding. If that fails, the bundle had less than one
  reserve of its own budget free, and the stop is reported as `OutOfMemory` instead of
  `Shutdown`. A bundle that stops while legitimately that close to its limit is also
  reported as exhausted.

## Runtime rules and budgets

- Empty batches are accepted and advance the revision.
- Malformed acknowledgement throws without acknowledging; nested acknowledgement is rejected; duplicate acknowledgement throws without stopping the session. A version mismatch stops it.
- `listen` requires both functions. An invalid replacement throws and preserves the previous handlers.
- A fatal without a listener is discarded but still stops the runtime.
- Exact wire objects reject symbol and non-enumerable unknown keys. Keys are capped at 32 UTF-8 bytes; unknown subtrees are not read.
- Proxy arrays use one observed bounded length; later getters may mutate later values.
- Lone surrogates are rejected in batches and replaced in console output.
- Timer IDs share one numeric space; numeric clears coerce, and no timer nesting clamp applies.
- Intervals schedule from callback start and skip missed ticks, preventing backlog bursts.
- Console inspection has depth three and at most 32 object keys; cycles and uninspectable values use markers.
- Default runtime budgets are 128 MiB heap (exhaustion is fatal; see Heap exhaustion), 512 KiB engine stack in release builds (1 MiB in debug builds), 1,024 queued ordered events plus latest-value state bounded as below, and 4 MiB native stack; configured engine stack may not exceed 1 MiB. Unoptimised QuickJS uses larger native interpreter frames: the gallery’s React commit traversal needs about 630 KiB in debug versus less than 90 KiB in release. The debug default uses the existing 1 MiB ceiling; the 4 MiB thread stack leaves 3 MiB beyond that ceiling for native entry, host callbacks and exception unwinding. Explicit `Limits::stack_bytes` values are unchanged. Engine and installation failures are asynchronous.
- `Handle::event` routes each event by `EventKind::delivery()` into one log that upholds the ordering rules in `docs/protocol.md`, Event delivery. Ordered and latest posts wake an idle JS thread the same way, and JS pops one entry per native turn.
  - **Ordered** events (press, focus, blur, key_down, key_up, submit, slide_start, slide_end) are FIFO. A post returns `QueueFull { reason: Capacity }` and drops that event when `Limits::message_capacity` ordered events are queued, or `QueueFull { reason: StateBudget }` when queuing it would hold more than `SEALED_STATE_BYTES` (8 MiB) of latest values in front of ordered events. Callers choose whether to retry; repeat key-down is droppable.
  - **Outline disclosure.** `disclosure` is ordered and discrete, with zero variable payload bytes and the same refusal rules as press. It never coalesces and adds no latest channel. Selection snapshots posted before an intent seal before it. Disclosure can wait for JS; receivers discard stale `rows_revision`/index identities after a structural commit, so queued rapid gestures may be lost during JS delay (protocol v36).
  - **Toolbar overflow.** `toolbar_overflow` (protocol v58) is ordered and discrete, with the same refusal rules as press, and adds no latest channel. Its `items` are at most 255 node IDs; `payload_bytes` reports 8 bytes each (at most 2,040), but an ordered event is bounded by the queue's count, not charged bytes, so 1,024 queued ones hold at most about 2 MiB of items. Latest values posted before it seal before it.
  - **Latest** events (`change_text`, image lifecycle, `value_change`, `list_range`, `selection_change`, `split_change`, `layout_change`, `at_end_change`) are keyed by (node, channel). The three image kinds share one `image` channel per node; `change_text` uses `text`; a Slider or Stepper's `value_change` uses `value`; a windowed list View's `list_range` uses `range`; a selectable list View's `selection_change` uses `selection` and charges 8 bytes per range plus the 128-byte entry overhead; a split View's `split_change` uses `split` and charges 24 bytes per pane (`size_of::<SplitPaneSnapshot>()`) plus the entry overhead, at most 6,144 + 128 bytes for 256 panes; the `layout_change` of an element that declares it uses `layout`, and the `at_end_change` of a View that declares it uses `at_end` (CTL-1). Those two do not share a channel: a node may declare both, and the newest value on a channel is the only one that arrives, so a frame would erase the answer to whether the view is at its end. A replaced `split_change` simply delivers the newer snapshot; it has no `sync` flag. A post replaces the key's pending value in place unless an ordered event was posted after that value; then it queues a new value behind that event, so the event is delivered after the value it followed. Latest posts are never refused for capacity or the sealed budget. Each value is charged its payload bytes plus 128 (`ENTRY_OVERHEAD_BYTES`); `value_change`, `list_range`, `layout_change` and `at_end_change` have no variable payload and are each charged 128.
  - **Coalescing.** A replacement in place delivers the newer snapshot. For `change_text`, `value_change` and `selection_change` it is a sync reply (`sync: true`) only if both snapshots were, so a reply never hides a native change. Between two ordered events a slider or stepper therefore delivers at most one `value_change`: its newest value and revision.
  - **Slider drags.** `slide_start` and `slide_end` are ordered and carry no value. Because a `slide_end` posted after a `value_change` seals that value in front of it, JS receives the drag's final value before `slide_end` and can report it from the completion callback. A `value_change` posted after `slide_end` (a later key step or range re-snap) is delivered after it.
  - Values after the newest ordered event are capped at `MAX_TAIL_KEYS` (400,000 keys) and `MAX_TAIL_BYTES` (85,274,368 bytes: 16,777,216 text bytes + 400,000 × 128 entry bytes + 100,000 × 128 fixed payload bytes + 262,144 × 8 aggregate selection-range bytes + 100,000 × 24 aggregate split-pane bytes). A node owns at most four latest channels: a windowed selectable list has `range` and `selection`, and `layout` and `at_end` if it declares those interests. Native posts `at_end` only for a View that scrolls exactly one axis, which a list does not, but a value posted before the View became a list may still be pending, so the cap counts it. Every other node owns fewer: a TextInput's `text`, an Image's `image`, a Slider or Stepper's `value` or a split View's `split`, with `layout` beside any but the Slider and Stepper and `at_end` beside `split` and `layout` on a View. A split View cannot carry `list` (`conflict`), so no node owns `split` beside `range` or `selection`. The key cap is therefore 4 × 100,000. Each pending `split_change` lists only the split's children as of its post, and native posts again whenever a subscribed split's pane list changes, so the panes of all pending split snapshots number at most `MAX_NODES` (a node has one parent); that is the 2,400,000-byte term. These caps are a backstop above every tree budget: only a producer that posts for destroyed nodes without retiring them reaches one. A post past one returns `StateFull` and drops that event; debug builds also assert.
  - `Handle::retire(nodes)` discards every pending latest value of those nodes, on all eight channels, and frees its budget. Call it with `ChangeSet::retired_channels` of an applied batch: the destroyed nodes that owned a channel (sliders, windowed lists and elements that declared `layout_change` or `at_end_change` among them), the surviving Views whose split, logical rows or selection was reset, and the surviving Views and Texts that gave up `layout_change` or `at_end_change` and own no channel any more. A survivor that gives up one interest and still owns a channel is not listed, because retiring it would drop that channel's value too; JS must ignore the stale value. A survivor in the list loses its pending `layout` and `at_end` values even if it still declares them, so native must treat it as never reported and post them again. The same goes for the
    `list_range` of a windowed list that starts another selection, or none: native forgets that it asked,
    and asks again if the list still lacks a row. For example, a destroyed slider's pending `value_change` or windowed list's pending `list_range` is never delivered. It never wakes JS and costs O(1) when no latest value is pending. Values JS already received for a destroyed node are discarded by JS (rule 5).
- Native producers post every event, slider events included, through `Handle::event`. After a batch applies, the main thread posts its input replies and then `ChangeSet::slider_events` (first one `sync: true` `value_change` per controlled slider owed a request reply, then one `sync: false` `value_change` per subscribed or controlled slider whose range patch changed its value, in op order), ahead of the focus events the same batch causes.
- The first apply fatal uses a dedicated one-slot channel and bypasses event capacity. Fatal delivery takes priority; later events and retires return `Stopped`, and queued events may be discarded. Duplicate fatals are ignored.

## Development heap

`dekto-runner <bundle.js> --development` explicitly selects a **256 MiB** heap through
`Limits::development()`. Without the flag the heap stays **128 MiB**, regardless of
the bundle's filename or contents. Stack and event budgets are identical in both modes.
This flag does not change the bundle: build with development React separately, for
example `pnpm build` then
`cargo run --release -p dekto-runner -- examples/gallery/dist/gallery.development.js --development`.

The gallery's 100,000-row windowed List mounts ten rows initially. The gallery
retains about **29.61 MB at mount and 29.70 MB after a press** in development,
versus **15.42 MB and 15.46 MB** in production (engine allocator bytes after full
GC, decimal MB; measured after GALLERY-HEAP). Its first commit emits **13,365 ops**. Before windowing, the
5,000 eagerly mounted rows cost **123.49 MB / 124.90 MB** in development and
**76.35 MB / 77.09 MB** in production, with **82,136 ops** at mount.

React development adds fiber debug fields, frozen objects with separate shapes,
and owner-stack Errors. The windowed gallery now completes the mount/press probe
under the default **128 MiB** budget; it no longer needs 256 MiB for that workload.
The explicit development budget remains **256 MiB** to provide transient headroom
for larger development apps without changing production limits or disabling React
diagnostics. This is a finite budget, not a guarantee that every development app
fits; exhaustion remains fatal in both modes.

## Refresh scripts

A runtime spawned with `dekto_js::Options::refresh` evaluates further scripts in the context
of its running bundle, so a development command can change the code of an app that keeps its
state. The option is false in every production run and cannot change after the spawn. No
`__dekto` member reaches it, so a bundle can neither ask for a refresh nor tell whether its
runtime takes them. `dekto-runner` sets it with `--dev` only.

- **Posting.** `dekto_js::Handle::refreshes` gives the runtime's `Refreshes`. Any thread
  calls `post(Refresh { number, name, source })`, which never waits for JS. One script
  waits at most: a newer one replaces one JS has not taken, which is then neither evaluated
  nor answered. The newest is the one posted last; the engine only echoes `number`. The
  caller bounds the source, as it bounds the bundle.
- **Refusals.** `post` returns `RefreshError::Disabled` when the option is off, without
  keeping or evaluating anything, and `RefreshError::Stopped` once the runtime has stopped
  (a fatal, heap exhaustion, a shutdown or the end of its run). Stopping drops the script
  that waits. An exception that escapes a task does not stop the runtime: refusing a session
  that failed that way is the runner's to do.
- **Evaluation.** The script runs as the bundle did: sloppy global code, under its own file
  name in stack traces. It sees the global object and the bundle's top-level `let`, `const`
  and `class` bindings, and declaring one of those again is a `SyntaxError`. It is one task,
  taken in the rotation of native turns ([Tasks and ordering](#tasks-and-ordering)), with
  the same heap and stack budgets, watchdog and exception reporting as every other.
- **Answer.** `Output::Refreshed { number, result }` follows the script and its microtasks,
  so it comes after every batch they commit and every exception or unhandled rejection that
  escapes them, and before anything a later task does. The renderer throws an uncaught
  render error again from a task of its own, so that exception comes after the answer.
  `result` is the script's completion value when that is a string, cut at
  `MAX_REFRESH_RESULT_BYTES` (65,536 UTF-8 bytes) on a character boundary. It is absent for
  any other value, for a string with a lone surrogate and for a script that threw.
- **No answer.** A script that stops the runtime (a malformed commit, heap exhaustion) or is
  interrupted by a shutdown is not answered; `Output::Stopped` follows. Nothing interrupts a
  script that never ends but a shutdown, so a caller that waits sets its own limit.

## Sessions in the runner

The runner keeps one `session::Session` per app session: its failure latch, retained
environment sample, timings and engine. Clipboard and Linking requests are gated by the
latch of the session that made them, and nothing of a replaced session reaches another.

- `sessions::host` gives a `Loader` (any thread) and a `Host` (main thread).
  `Loader::load` reads the bundle (at most 32 MiB) and opens its assets directory on the
  calling thread; a failure is returned and the running session goes on. Otherwise the
  newest unserved load replaces the running session.
- Replacement happens in one main-thread turn: the old session's reports wait, its
  transport stops, its engine is interrupted and a helper thread joins it, then the new
  engine starts and `Started` precedes everything it reports. The windows the old
  session opened beside the main one close in the same turn, before the new engine
  starts, and the new session re-opens what its first render mounts. A load the window
  refuses lets the waiting reports through and leaves those windows open.
- A session fails when an exception escapes a task or a microtask (in a production bundle
  too an uncaught React render error is one, see Heap exhaustion), when its JS stops
  (decode, version, apply, heap exhaustion, engine failure) or when its engine cannot
  start. An unhandled promise rejection is reported and does not fail it. When the session
  of a process that runs one bundle (`dekto-runner <bundle.js>`) fails, for any of these
  reasons, every window of the session keeps its last frame and says over it "This app
  stopped because of an error." (in the window's own inks;
  [window.md](gpui/components/window.md#stop-notice)), and the windows beside the main
  one close natively from then on. Why is printed to standard error only. A batch the window rejects is announced in the main-thread turn that rejected it,
  without waiting for JS, which may never return to take the rejection in; every other
  stop is announced by the JS thread behind the batches it queued before. A shutdown is no
  failure and shows nothing. `dekto-runner --dev` never shows the notice: the command's
  error screen replaces the session.
- Under `--dev` the same `Loader` takes refreshes: `Loader::refresh` reads a script on the
  calling thread (at most 32 MiB, UTF-8) and gives it to the session that has the window,
  without waiting for JS. A session that has failed, another session than the one named and a
  run without `--dev` refuse it before the file is read. The runner gives the engine one
  script at a time; behind one that is not answered yet, the newest waits and replaces an
  older one that waits. Each refresh that was asked for ends in exactly one
  `Observation::Refresh`: done with the script's text result, superseded, refused with the
  reason, failed (an exception failed the session first, and is reported first), replaced
  (the session was), or stopped (the session stopped or the app ended). Each becomes one line
  to the command ([dev.md](dev.md#refreshes)).
- A session that fails, or whose engine cannot start, keeps its queue open, so the window
  goes on holding the last frame of the session before (the renderer's 2 s bound starts
  again with each replacement). The failed engine's commits and alerts are dropped and its
  host requests rejected. A first batch that native rejects shows its empty tree at once.
- A JS thread that never ends delays neither a replacement nor a quit. Quit waits only for
  the running session's thread, then at most 200 ms for native module workers
  ([Native modules](#native-modules-host-interface-5)), then at most 200 ms for the HTTP
  workers ([Fetch in the runner](#fetch-in-the-runner)), then at most 1 s for the file
  worker (`FILES_STOP_WAIT`, [Files](#files-host-interface-9)); an older JS thread, a module still inside a
  call and an HTTP worker inside a name lookup or a TCP connect end with the process.
- Every session's file calls go to the process's one file worker
  (`crates/dekto-runner/src/files.rs`). A replaced session's queued calls complete
  `stopped`, and quit stops the worker after the HTTP client: queued calls complete
  `stopped`.
- `Observer::observe` is called on the main thread and on JS threads and must return
  promptly.
- `dekto-runner <bundle.js>` exits 1 if its session failed, so not for an unhandled
  rejection alone. A `Host` process exits 1 only if the process itself could not run.

`dekto-runner --dev` is such a `Host`; its lines are in
[dev.md](dev.md#line-protocol-1). Threads of their own read and validate its stdin,
read bundles (the newest load only) and write its stdout, so a CLI that stops reading
delays neither the main nor a JS thread, and a bundle that never ends delays neither `quit`
nor the end of stdin.

- The process's stdout carries the protocol's lines only; its file descriptor is duplicated
  and then pointed at stderr, so nothing a library prints gets between them.
- Every queue is bounded: what may be dropped and what never is, the limits, and the one wait
  of the main thread for the CLI, at the end, are in dev.md.

## Environment

| Global                                                                                                                                                                                         | Contract                                                                                                                                                                                        |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `console.log/info/warn/error/debug`                                                                                                                                                            | Forwarded to native with a level and one string. Strings pass through; other values are rendered with a simple inspector (primitives, arrays, plain objects, `Error` with stack). Never throws. |
| `setTimeout(fn, ms?, ...args)` / `clearTimeout(id)`                                                                                                                                            | Standard semantics. Delay is clamped to 0..=2^31−1 ms; NaN becomes zero. Ids are positive integers, unique per runtime.                                                                         |
| `setInterval(fn, ms?, ...args)` / `clearInterval(id)`                                                                                                                                          | Standard semantics; shares the id space with timeouts.                                                                                                                                          |
| `setImmediate(fn, ...args)` / `clearImmediate(id)`                                                                                                                                             | Runs `fn` as a task, after the current task and its microtasks.                                                                                                                                 |
| `queueMicrotask(fn)`                                                                                                                                                                           | Standard semantics.                                                                                                                                                                             |
| `performance.now()`                                                                                                                                                                            | Monotonic milliseconds since the runtime started, with sub-millisecond resolution.                                                                                                              |
| `atob(data)` / `btoa(data)`                                                                                                                                                                    | From the engine. Standard semantics; invalid input throws a `DOMException` named `InvalidCharacterError`.                                                                                       |
| `DOMException`                                                                                                                                                                                 | From the engine. The standard constructor `(message?, name?)`, with `name`, `message` and the legacy `code`.                                                                                    |
| `Event`, `EventTarget`                                                                                                                                                                         | Installed by the web prelude. See [Web globals](#web-globals-host-interface-7).                                                                                                                 |
| `AbortController`, `AbortSignal`                                                                                                                                                               | Installed by the web prelude, with `AbortSignal.abort`, `.timeout` and `.any`. See [Web globals](#web-globals-host-interface-7).                                                                |
| `URL`, `URLSearchParams`                                                                                                                                                                       | Installed by the web prelude; parsing and form-urlencoding are native. See [Web globals](#web-globals-host-interface-7).                                                                        |
| `TextEncoder`, `TextDecoder`                                                                                                                                                                   | Installed by the web prelude; UTF-8 only. See [Web globals](#web-globals-host-interface-7).                                                                                                     |
| `fetch`, `Headers`, `Request`, `Response`                                                                                                                                                      | Installed by the web prelude; response bodies stream and requests go to the runner's HTTP client. See [Web globals](#web-globals-host-interface-7) and [Networking](host-apis.md#networking).   |
| `ReadableStream`, `ReadableStreamDefaultReader`, `ReadableStreamDefaultController`                                                                                                             | The Streams standard's, without byte streams. Loaded on first use. See [Globals that load on first use](#globals-that-load-on-first-use-host-interface-10).                                     |
| `WritableStream`, `WritableStreamDefaultWriter`, `WritableStreamDefaultController`, `TransformStream`, `TransformStreamDefaultController`, `CountQueuingStrategy`, `ByteLengthQueuingStrategy` | The Streams standard's. Loaded on first use.                                                                                                                                                    |
| `TextDecoderStream`, `TextEncoderStream`                                                                                                                                                       | The Encoding standard's, UTF-8 only like `TextDecoder`. Loaded on first use.                                                                                                                    |
| `crypto`, `Crypto`                                                                                                                                                                             | `getRandomValues` and `randomUUID` only, from the operating system's random source; there is no `subtle`. Loaded on first use.                                                                  |
| `Blob`, `File`, `FormData`                                                                                                                                                                     | The File API's and the XMLHttpRequest standard's, without `new FormData(form)`. Loaded on first use. See [Globals that load on first use](#globals-that-load-on-first-use-host-interface-10).   |
| `structuredClone(value, { transfer? })`                                                                                                                                                        | The HTML standard's, for plain data. Loaded on first use. See [Globals that load on first use](#globals-that-load-on-first-use-host-interface-10).                                              |
| `WebSocket`, `MessageEvent`, `CloseEvent`                                                                                                                                                      | The WebSocket standard's, on the runner's own client. Loaded on first use. See [What native guarantees for sockets](#what-native-guarantees-for-sockets).                                       |

Non-function callbacks throw `TypeError`. String callbacks are not evaluated.

## Web globals (host interface 7)

A prelude in the engine crate, `crates/dekto-js/src/web.js` with `web/body.js`, runs in every
session after the host functions and before the bundle. It installs `Event`, `EventTarget`,
`AbortController`, `AbortSignal`, `URL`, `URLSearchParams`, `TextEncoder`,
`TextDecoder`, `Headers`, `Request`, `Response` and `fetch` as the web platform does:
writable, configurable, non-enumerable properties of `globalThis`. A bundle pays no bytes
for them. The prelude ships with the runner, so its behaviour follows the host interface,
not the bundle. What an app sees of the network (policy, limits, error codes, redirects,
TLS) is in [host-apis.md](host-apis.md#networking).

- **Shape.** Each is a class with the standard `name`, `length`, prototype chain
  (`AbortSignal` extends `EventTarget`) and `Symbol.toStringTag`. Prototype methods and
  accessors are non-enumerable, as JS classes make them (WebIDL makes them enumerable; no
  code we know of depends on that). Missing required arguments, a wrong receiver and a
  value of the wrong type throw a `TypeError`, as WebIDL does. Instances have no own
  properties; their state is private.
- **Private helpers.** URL parsing and setters, form-urlencoding, UTF-8 encoding and
  decoding, and fetch's request primitive (`send` and `cancel`) are native functions
  passed to the prelude as arguments of its closure. They are not on `globalThis`,
  `__dekto` or any prototype, a bundle cannot reach them through any object or stack
  frame, and they validate everything they receive.
- **Replacing a global.** A bundle may replace or delete any of these globals (to install
  a mock, say). The prelude captured every builtin it uses before the bundle ran, so a
  replaced global or a patched prototype (`Array.prototype.push`, `Function.prototype.call`,
  the typed-array getters, `setTimeout`, `DOMException`…) does not change how the others
  behave. The change lasts until the session ends: a reload or a new session installs fresh
  globals.
- **`Event`, `EventTarget`.** A minimal DOM: there is no tree, so an event's path is its
  target. `addEventListener(type, callback, options)` takes a function or an object with
  `handleEvent`, and `capture`, `once`, `passive` and `signal`; a duplicate (same type,
  callback and capture) is ignored. Capturing listeners run before the others, as at a DOM
  target. `stopPropagation`, `stopImmediatePropagation`, `preventDefault` (ignored in a
  passive listener or for a non-cancelable event), `composedPath`, `returnValue`,
  `cancelBubble` and `timeStamp` (`performance.now()` at construction) behave as the DOM
  standard says. Dispatching an event that is being dispatched throws a `DOMException`
  named `InvalidStateError`. `isTrusted` is true only for the events the prelude fires.
  An exception a listener throws does not stop the dispatch: it is reported from a
  microtask, under the ordinary task exception policy ([Tasks and ordering](#tasks-and-ordering)).
- **`AbortController`, `AbortSignal`.** `new AbortSignal()` throws. `abort(reason?)`
  aborts once; the default reason is a `DOMException` named `AbortError` ("signal is
  aborted without reason"). Aborting runs the signal's internal steps (such as removing a
  listener added with that `signal`), then fires a trusted `abort` event; `onabort` keeps
  the place in the listener order where it was first set. `AbortSignal.abort(reason?)`
  returns an aborted signal. `AbortSignal.timeout(ms)` converts `ms` as WebIDL
  `[EnforceRange] unsigned long long` (NaN, ±Infinity, a negative number or one above
  2^53−1 throws a `TypeError`; fractions truncate) and aborts with a `DOMException` named
  `TimeoutError` ("signal timed out") from an ordinary `setTimeout` task, so the delay is
  clamped like any timer's. `AbortSignal.any(signals)` returns a signal that is already
  aborted with the first aborted signal's reason, or that aborts with the reason of the
  first of them to abort; an `any` signal follows the sources of an `any` signal it is
  given. Every dependent signal is marked aborted before any listener of the source runs,
  and the source's listeners run before the dependents'. A source holds a dependent weakly
  unless the dependent has `abort` listeners or internal steps, so a long-lived signal
  does not keep every `any` made from it, and a dependent with listeners still fires after
  the bundle drops it.
- **`URL`.** `new URL(url, base?)` parses with the WHATWG URL standard; failure throws a
  `TypeError` ("Invalid URL"). It has every standard getter and setter, `origin`,
  `searchParams` (one object per URL, live in both directions), `toString`, `toJSON`,
  `URL.parse` and `URL.canParse`; no `createObjectURL`. A URL is at most 32,768 UTF-8 bytes
  (fetch's URL limit): a longer input throws a `RangeError` (and `URL.parse` returns null,
  `URL.canParse` false), and a setter whose result would be longer is ignored, as the
  standard's setters ignore every value they cannot use. The `href` setter throws a
  `TypeError` for a value that does not parse, and a `RangeError` for one over the limit.
- **`URLSearchParams`.** The constructor takes a string (one leading `?` is stripped), a
  record, a sequence of pairs (each exactly two items, else `TypeError`) or another
  `URLSearchParams`. `append`, `delete(name, value?)`, `get`, `getAll`, `has(name, value?)`,
  `set`, `sort` (stable, by UTF-16 code units), `forEach`, `size`, `toString`, `entries`,
  `keys`, `values` and `[Symbol.iterator]`; iterators are live. Names and values are
  USVStrings: lone surrogates become U+FFFD. When the params belong to a URL, a change that
  would make the URL longer than 32,768 bytes throws a `RangeError` and changes neither.
  A form string of more than 16 MiB is refused with a `RangeError`.
- **`TextEncoder`.** `encoding` is `"utf-8"`; `encode(input = "")` returns a new
  `Uint8Array` (lone surrogates become U+FFFD). `encodeInto(source, destination)` writes into
  the `Uint8Array` it is given, also one over a `SharedArrayBuffer` or a resizable buffer, and
  returns `{read, written}`: how many UTF-16 code units it took and how many bytes it wrote. It
  stops before the first character that does not fit whole, touches no byte after `written`,
  and does no more work than the destination's length asks for, however long the source is. A
  detached destination has no room (`0` and `0`). Anything but a `Uint8Array` is a `TypeError`.
- **`TextDecoder`.** UTF-8 only: the labels `utf-8`, `utf8`, `unicode-1-1-utf-8`,
  `unicode11utf8`, `unicode20utf8` and `x-unicode20utf8`, ASCII case-insensitive and
  trimmed of ASCII whitespace; any other label is a `RangeError`. `fatal` turns malformed
  input into a `TypeError` ("The encoded data was not valid utf-8"); otherwise each maximal
  ill-formed subsequence becomes one U+FFFD. One leading BOM is stripped unless
  `ignoreBOM`. `decode(input?, {stream})` takes an `ArrayBuffer`, a `SharedArrayBuffer` or
  any view; a detached buffer decodes as empty. With `stream: true` an incomplete trailing
  sequence (at most 3 bytes) is held for the next call; a call without `stream` decodes
  what is held (one U+FFFD, or a `TypeError` when fatal) and starts over. At most 16 MiB is
  decoded per call (`RangeError` above).
- **`Headers`.** `new Headers(init?)` takes a `Headers`, an iterable of `[name, value]`
  pairs (each exactly two items) or a record. Names and values are WebIDL ByteStrings: a
  code unit above U+00FF throws a `TypeError`. A name must be an HTTP token and is
  lower-cased; a value is trimmed of tab, space, CR and LF and must then hold no NUL, CR
  or LF (`TypeError`). `append`, `delete`, `get` (the name's values joined by `", "`, or
  null), `getSetCookie`, `has`, `set`, `forEach`, `entries`, `keys`, `values` and
  `[Symbol.iterator]`. Iteration is sorted by name (UTF-16 code units) and combines each
  name's values, except that every `set-cookie` value is its own pair; iterators are live.
  A network response's headers are immutable: changing them throws a `TypeError`. There
  are no forbidden header names in JS: the native client owns `accept-encoding`,
  `connection`, `content-length`, `expect`, `host`, `keep-alive`, `proxy-connection`,
  `te`, `trailer`, `transfer-encoding` and `upgrade`, and drops them if a request sets
  them. Native also refuses a control byte other than tab in a value (the request rejects
  with `code: "invalid_argument"`), which the standard allows.
- **Bodies.** A request or constructed response body is a string (sent as UTF-8, lone
  surrogates as U+FFFD; default `Content-Type: text/plain;charset=UTF-8`), a `String`
  object (as its string), a `URLSearchParams` (its form serialisation;
  `application/x-www-form-urlencoded;charset=UTF-8`), an `ArrayBuffer` or any
  `ArrayBufferView` (its bytes; no default type; a detached buffer is an empty body), a
  `Blob` (its bytes; its `type`, if it has one), a `FormData` (the HTML standard's
  `multipart/form-data` encoding, whose type names the boundary),
  `null` or `undefined` (none). A number, boolean or bigint is sent as its string, as
  WebIDL converts it. Anything else, a `SharedArrayBuffer` and views of one included, is a
  `TypeError`: Dekto refuses an unknown object rather than send `"[object Object]"`.
  A `ReadableStream` as a request's body is refused too. A response can be made from one that is
  neither locked nor read (else a `TypeError`); it has no default type and its chunks must be
  `Uint8Array`s. A `Content-Type`
  the app sets is kept. The bytes are copied when the `Request` or `Response` is made,
  so changing the source afterwards changes nothing. A string, `URLSearchParams`, `Blob` or
  `FormData` body over 16 MiB is a `TypeError` with `code: "too_large"`; the bytes of the last
  two are not joined first.
- **Reading a body.** `text()` (UTF-8, malformed sequences as U+FFFD, one leading BOM
  stripped), `json()` (`JSON.parse` of `text()`: invalid JSON rejects with a
  `SyntaxError`), `arrayBuffer()` and `bytes()` (a `Uint8Array`) each return a promise and
  read the body once: a second read rejects with a `TypeError`, and `bodyUsed` is then
  true. A null body reads as empty every time and is never used. `blob()` gives a `Blob`
  whose `type` is the last `Content-Type` header in lower case, or `""` if it holds a
  character outside of printable ASCII; unlike the standard's, it is not parsed as a MIME type.
  `formData()` rejects with a `TypeError` whose `code` is `"unsupported"` and reads nothing.
- **`body`.** A request's is always `null`. A response's is a `ReadableStream`, the same one
  each time until the response is cloned, or `null` for a null body: that of a HEAD request or of status 204, 205 or 304.
  Its chunks are `Uint8Array`s, each over a buffer of its own. Making the stream asks native
  for nothing. One read that waits asks for the next bytes, one ask at a time, and nothing is
  asked for ahead. A body that had already arrived, or that was given to `new Response` as
  bytes, is one chunk. `bodyUsed` is true once the body was read, piped or cancelled. While a
  reader holds the stream, the reading methods reject and `clone()` throws a `TypeError`.
  Cancelling the stream, as leaving a `for await` loop early does, cancels the request.
- **The fast path.** A reading method on a body from the network that no read was made of asks
  native for all of it at once, also when `response.body` was looked at. It makes no stream
  object, and an app that only calls these methods never loads `streams.js`.
- **`Request`.** `new Request(input, init?)` takes a URL string, a `URL` (its string) or
  a `Request`. A string is parsed without a base: a relative URL is a `TypeError`
  ("Invalid URL"), and so is a URL with a user name or password. A URL over 32,768 bytes
  is a `TypeError` with `code: "too_large"`. `init` members: `method` (an HTTP token;
  `DELETE`, `GET`, `HEAD`, `OPTIONS`, `POST` and `PUT` are upper-cased in any case,
  others are kept as written; `CONNECT`, `TRACE` and `TRACK` in any case are a
  `TypeError`), `headers`, `body` (a `GET` or `HEAD` request with a body is a
  `TypeError`), `redirect` (`"follow"`, the default, `"error"` or `"manual"`) and `signal`
  (an `AbortSignal` or null). Other members (`mode`, `credentials`, `cache`, `referrer`,
  `referrerPolicy`, `integrity`, `keepalive`, `priority`, `duplex`, `window`) are
  ignored, and the getters read the standard's defaults (`"cors"`, `"same-origin"`,
  `"default"`, `"about:client"`, `""`, `""`, `false`, `"half"`; `destination` is `""`).
  The request's `signal` is its own signal, which follows the one given. Made from a
  `Request` without a new `body`, it takes that request's body, which is then used (a
  used one is a `TypeError`); `init.headers`, if given, replaces the headers. `clone()`
  copies the body (a used one is a `TypeError`) and follows the same signal. `url` keeps
  a fragment; the client never sends it.
- **`Response`.** `new Response(body?, init?)`: `status` (WebIDL `unsigned short`, then
  200–599, else a `RangeError`; default 200), `statusText` (a reason phrase: tab, space,
  visible ASCII and bytes from 0x80, else a `TypeError`; default `""`) and `headers`. A
  body with status 101, 103, 204, 205 or 304 is a `TypeError`. Its headers can be changed.
  `Response.json(data, init?)` (a `TypeError` when `JSON.stringify` gives `undefined`;
  default `Content-Type: application/json`) and `Response.error()` (`type` `"error"`,
  status 0, immutable headers). No `Response.redirect`. Getters: `type` (`"basic"` from
  the network, else `"default"` or `"error"`), `url` (`""` unless from the network),
  `redirected`, `status`, `ok` (200–299), `statusText`, `headers`, `body` and `bodyUsed`.
  `clone()` (a `TypeError` for a used or locked body) keeps the type, URL, status and headers.
  It copies a body that has arrived. One that is still coming is read by both responses
  through a `tee`: what one has read and the other has not stays on the engine heap, without a
  limit of its own, and the clone gets copies of the chunks. `text()` and the like then
  collect the chunks, at most 16 MiB of them (`too_large`).
- **`fetch(input, init?)`.** Builds a `Request` from its arguments and returns a promise.
  It never throws: every argument error rejects. It needs no acknowledgement and no
  window: a bundle may fetch at module top level. The promise resolves once the response's
  head has arrived, whatever its body does, with a `Response` whose `type` is
  `"basic"`, `url` the final URL after redirects, `redirected` whether a redirect was
  followed, `status` the status code, `statusText` always `""` (the client does not report
  the reason phrase) and immutable `headers`. Repeated names stay apart, each name's
  values in the order received; names come in the order they first appeared, with all
  of a name's values together (`getSetCookie` returns each `set-cookie` in order; there
  is no cookie jar). Header values reach JS one byte per code unit. A status outside 200–299 resolves; only a failure
  rejects. With `redirect: "manual"`, a 3xx response resolves as itself (with its
  `location` header), as in Node and Deno: there are no opaque responses. `fetch(request)`
  uses the request's body, which is then used.
- **Failures.** A request the client refuses or that fails rejects with a `TypeError`
  whose message is `"Network request failed: "` and the reason (never a URL, header or
  body), and whose own enumerable `code` is one of the codes in
  [host-apis.md](host-apis.md#networking). A refusal at admission (`reentrant`,
  `stopped`, `unavailable`, `busy`, `token_exhausted`, `too_large`, `invalid_argument`)
  rejects at once; the rest reject when the client reports them. A body that fails after the
  head rejects what reads it, then or later, with the same `TypeError`, and errors its stream.
  If nobody reads it, nothing is reported.
- **`cause` of a failure.** Libraries made for Node send a request again when the error, or the
  `cause` it has, carries one of Node's codes. So a `TypeError` of the network whose `code` is
  one of these three also has an own `cause`, which is not enumerable: an `Error` with the same
  reason as its message and Node's name as its `code`.

  | `code`     | `cause.code`                                                                                |
  | ---------- | ------------------------------------------------------------------------------------------- |
  | `connect`  | `ECONNREFUSED`, or `ECONNRESET` when the connection broke before the whole body had arrived |
  | `protocol` | `ECONNRESET`                                                                                |
  | `timeout`  | `ETIMEDOUT`                                                                                 |

  Native decides the name, so the two kinds of `connect` keep theirs.
  The names are approximate, because one of our codes covers what Node tells apart: `connect` is
  also a name that did not resolve and a server that closed the connection without answering, so
  it does not prove that the server never had the request. `protocol` is also an answer that is
  not HTTP. Every other code is of a failure that the next try would meet again, or one of this
  session and not of the network, and has no `cause`. Neither has an argument error or an
  abort. App code should read `code`.
- **Abort.** With an aborted `signal`, `fetch` rejects with `signal.reason` and sends
  nothing. Aborting while the request is in flight rejects the promise with
  `signal.reason` at once, inside `abort()` (so its reactions run as microtasks after
  it), forgets the request and cancels it in the client; a response that arrives later is
  dropped. The default reason is a `DOMException` named `AbortError`;
  `AbortSignal.timeout(ms)` gives one named `TimeoutError`. The signal stays connected until
  the body has ended. Aborting before that cancels the request, errors the stream and rejects
  a read or `text()` that waits, and all later ones, with `signal.reason`. Once the body has
  arrived, read or not, aborting changes nothing. A signal used by many requests keeps nothing
  of a request once its body has ended or its response was let go of.

### What native guarantees

The request primitive the prelude calls checks everything again on the JS thread, at
admission and before anything is allocated, as module calls are checked
([Native modules](#native-modules-host-interface-5)): exact own keys, no proxies, each
member read once with `[[Get]]` while no borrow is held, and every cap of
`dekto_core::http` before the bytes it bounds are copied.

- At most `MAX_IN_FLIGHT` (256) requests per session are in flight, from admission until
  JS takes the end of the response's body or a failure, or until the request is aborted or
  its response let go of (`busy` past that). Tokens never wrap.
- At most `MAX_REQUEST_BYTES_IN_FLIGHT` (32 MiB) of request bodies are held per session,
  charged before the body is copied and until the response's head reaches JS. A body over `MAX_REQUEST_BODY_BYTES` (16 MiB) is
  `too_large`; one that fits that cap but not what the session has left is `busy`.
- A request body is copied once into native memory, with a borrowed view of the buffer
  (`crates/dekto-js/src/web/bytes.rs`, the second narrow `unsafe` in dekto-js after the
  heap probe), so a view of a resizable buffer is copied at its length when sent.
- A response reaches JS as its head and then its body, in parts that are each asked for, or
  whole. The head also says whether a body follows. The prelude asks for nothing until the app
  reads, then for all of it, or for the next part when the app reads the stream. A short body
  that ends before that comes whole, unasked.
- A body part is copied once onto the engine heap as a new `ArrayBuffer`, so the
  heap limit bounds what a bundle keeps. The native copy is released when JS takes it.
- Heads, parts and failures reach JS in the order they arrived, one per native turn, after
  module replies and before node events in the rotation. So a response takes two turns: its
  head's and its body's. The session's lane queues at most two of them for a request and
  refuses any that is out of turn: a second head, a part before the head, one while another
  waits or that nothing asked for, and anything after the last. One for an aborted request is
  dropped, never queued.
- A client that loses a request or its body without ending it fails it `crashed`.
- A response that JS lets go of before its body ended is cancelled when the engine frees it,
  which needs no collection unless the bundle put it in a reference cycle. A stream object is
  in one, so a response whose `body` was looked at, or that was cloned while it was coming, is
  cancelled by the next collection, unless the app cancels the stream, or by the client's
  limits. A signal the app still holds never keeps a response. What native kept for it goes
  with the next request or the next arrival.
- A fatal, a shutdown or the end of the runtime cancels every request still in flight, bodies
  included, and closes the session's lane: nothing that arrives later reaches JS.

### What native guarantees for sockets

`WebSocket` (`crates/dekto-js/src/web/socket.js`) is built on private functions that only
the prelude has. This is what the engine holds to for it
([WEB-SOCKET](decisions/WEB-SOCKET.md)).

- `open` judges its arguments before anything else, so a bad or repeated subprotocol is
  `invalid_argument` even with no client or no place left. `send` returns the byte count of
  its data, text or binary, whether or not the session still has that socket; nothing is
  sent when it does not. The `message` of a socket's end, and of what its functions throw,
  is `dekto_core::socket::failure_text`, not `HttpError`'s text.
- A session has at most `MAX_SOCKETS` (16), connecting and closing ones included. One more is
  refused `busy`, as it is when the client can have no more. A socket's place is free when JS
  hears that it is over.
- Its opening, its messages and its end reach JS in the order they came, one per native turn,
  after HTTP arrivals and before a refresh script in the rotation. All sockets share that one
  turn and one queue, so one that always has a message holds up no other source, and another
  socket only for the messages that waited before it.
- A message is copied once onto the engine heap, as a string or a new `ArrayBuffer`. The
  client's hold on it goes back then, before JS looks at it, and also whenever it is dropped
  instead.
- From the moment JS closes a socket it hears only of the end: what waits is dropped, and so is
  what the client was about to deliver.
- The end is never refused. Anything else is dropped when it comes for a socket that JS closed
  or no longer has, or for a session that has ended. A client that breaks the order, or goes on
  past `MAX_UNTAKEN_MESSAGES` (256) or `MAX_UNTAKEN_MESSAGE_BYTES` (1 MiB) that JS has not
  taken, or loses the socket's events, ends it `crashed`: passing over a message would leave a
  hole nobody sees.
- A fatal, a shutdown or the end of the runtime closes every socket with code 1001, going away,
  and closes the session's lane: nothing that arrives later reaches JS.

### Fetch in the runner

The runner has one HTTP client per process, `dekto_net::Client`, and gives each session
its own `dekto_net::Owner` of it, which the session's engine receives as
`dekto_js::Options::http`, beside `dekto_js::Options::sockets` for `WebSocket`. A runner
that passes none (`NativeHttp::default()`, `NativeSockets::default()`) makes every request
reject and every socket fail `unavailable`.

- The client runs at most `MAX_WORKERS` (6) requests at once, over all sessions and
  hosts. A body that waits for JS to ask for it is lent its thread and leaves the six
  ([NET-STREAM](decisions/NET-STREAM.md#lending)), at most `MAX_STREAMS` (32) at a time.
  That is every body that the app streams, and one that reached 16 MiB, or announced more,
  before the app read it. The threads are named `dekto-net-<n>`, where `n`
  only goes up. They start on demand: a process
  whose bundle never calls `fetch` starts none. With the first response body one more
  thread starts, `dekto-net-clock`, which ends a body that is past its limits
  ([NET-STREAM](decisions/NET-STREAM.md#the-clock)). Each open WebSocket has a thread of its
  own besides, `dekto-net-socket`, and while it connects a second one, `dekto-net-dial`, for the
  lookup and the TCP connect, gone when both are over. The other requests wait in one queue
  and start in submission order, whichever session submitted them.
- Each session holds at most `MAX_UNTAKEN_BYTES` (32 MiB) of response bodies that have
  arrived but that JS has not taken. At that mark its next request is refused `busy` and
  its queued requests wait; other sessions' requests are not held up.
- Abort removes a queued request, which never reaches the server, and closes a running
  one's connection at once, unless it is still resolving the host name or connecting:
  then the worker gets out within the 15 s connect limit.
- A session that ends or is replaced (a `dekto dev` reload, an update replacement or
  rollback, a window close, a quit) has its owner closed in the main-thread turn that
  ends it, after its engine is interrupted and whether or not its JS thread ever ends:
  queued requests never start and running ones have their connections closed, and the
  server of each open socket is told 1001, if that can be written at once. The ending
  session's code never sees any of them settle. A session that fails while its engine keeps
  running keeps `fetch` and its open sockets until it is replaced or the app quits.
- On quit, after the native modules, the client stops: queued requests are dropped,
  running ones have their connections closed, open sockets end as above, later requests
  and sockets are refused `busy`, and the quit waits for the workers at most
  `dekto_net::STOP_WAIT` (200 ms). A worker inside a name lookup or TCP connect is left to
  end with the process.

## Globals that load on first use (host interface 10)

`crates/dekto-js/src/web/load.js` runs after `web.js` and before the bundle. It defines each
of these globals as a configurable, non-enumerable accessor;
`crates/dekto-js/src/web/load.rs` holds the files.

- **First read.** Reading one (a `typeof` counts) compiles and runs its file once, and every
  global of that file becomes the plain writable, configurable, non-enumerable property it
  is on the web platform. `in`, `Object.keys` and `Object.getOwnPropertyDescriptor` load
  nothing.
- **Replacing one.** Assigning, redefining or deleting a global replaces it like any other
  and loads nothing. A later load for another global of the file leaves it as the bundle
  made it.
- **What a file uses.** Only syntax and the built-ins captured before the bundle ran, so a
  patched prototype or a replaced global changes nothing. One exception, which the Streams
  standard has too: a promise the app returns from `pull`, `cancel` or `start` is looked at
  through its own `constructor`.
- **A load that fails** (out of heap or stack) throws the engine's error out of the read and
  changes nothing. The next read tries again.
- **Eight files.** `streams.js` holds the three `ReadableStream` globals, `transforms.js` the
  other nine of the streams, `random.js` the two of `crypto`, `blob.js` `Blob`, `File` and
  `FormData`, `clone.js` `structuredClone`, and `socket.js` `WebSocket`, `MessageEvent` and
  `CloseEvent`.
  Reading one of the nine runs `streams.js` too, but turns only the nine into plain properties. `body-streams.js` defines no
  global: it and `streams.js` run when the bundle first reads a response's `body`, or clones a
  response that is still coming, and no global is replaced by that. `multipart.js` defines none
  either: it and `random.js` run when a `FormData` first becomes a body. `x instanceof FormData`
  runs `blob.js` alone, and `blob.stream()` runs `streams.js`.
- **Cost.** A session that uses none of them keeps about 30 KB of heap for them. `streams.js`
  keeps about 86 KB more, and `transforms.js` about 106 KB or `body-streams.js` about 19 KB on
  top of that; `random.js` keeps about 8 KB, `clone.js` about 47 KB and `blob.js` about 56 KB,
  with about 12 KB more for `multipart.js`. `socket.js` keeps about 52 KB. The first `x
  instanceof FormData` of a session compiles `blob.js`, which takes about 0.4 ms in an
  unoptimised build.
- **Streams.** `ReadableStream` has `start`, `pull`, `cancel`, a queuing strategy, `getReader`,
  `cancel`, `tee`, `pipeTo`, `pipeThrough`, `values`, async iteration and
  `ReadableStream.from`. A source with a `type` (byte streams), a reader with a `mode` (BYOB), a
  sink with a `type` and a transformer with a `readableType` or `writableType` are refused.
  Streams cannot be transferred, and there is no `CompressionStream`.
- **`for await`.** The engine's own loop differs from the language in two ways. When `next()`
  fails, it calls the iterator's `return()`, which the language does not; a stream that failed
  then rejects once more with nobody to hear it, and that is reported as an unhandled
  rejection. When the loop's body throws, it calls `return()` as it should but does not wait for
  it, so the loop ends before the source's `cancel` has. The tools in `dekto-cli` write every
  `for await` out as a plain loop without either fault, in production bundles, development
  bundles and the modules of Fast Refresh, packages included. Only code that did not go through
  them meets the engine's loop: a bundle made by other means, or text given to `eval` or
  `new Function`. `for of` is right in both.

  A loop that was written out does not check that `next()` gave an object: a broken iterator
  whose `next()` resolves to a number, a string or a boolean, which the language refuses with a
  `TypeError`, makes it go round for ever. No timer, input or other callback of the app runs
  then. The watchdog of a full heap
  ([Heap exhaustion](#heap-exhaustion)) does not end it. A reload does, and so does
  quitting. `undefined` and `null` do throw a `TypeError`. No stream of this host and no async
  generator gives such a result.
- **Piping and signals.** `pipeTo` and `pipeThrough` take `preventClose`, `preventAbort`,
  `preventCancel` and `signal`. An app listener that stops the signal's event from going
  further does not stop the pipe from ending.
- **Text.** `TextDecoderStream` takes `fatal` and `ignoreBOM`. A character cut over chunks is
  decoded whole, and one that is unfinished at the end becomes U+FFFD, or an error when `fatal`.
  `TextEncoderStream` joins a surrogate pair cut over two chunks.
- **`crypto`.** `getRandomValues(array)` fills an integer typed array, `BigInt64Array` and
  `BigUint64Array` included, and returns it. It writes the bytes the array covers now, so an
  empty or detached one is returned as it is. Anything else throws a `DOMException` named
  `TypeMismatchError`, and an array of more than 65,536 bytes one named `QuotaExceededError`.
  `randomUUID()` returns a version 4 UUID in lower case. The operating system is the only
  source (`crates/dekto-js/src/web/random.rs`): when it fails, both throw a `DOMException`
  named `OperationError`. A call that throws leaves the array as it was. `new Crypto()` throws
  a `TypeError`.
- **`Blob` and `File`.** A Blob keeps its bytes in one array in the engine's heap that no
  bundle can reach: the constructor copies what it is given and every read gives a new copy.
  `slice()`, a `File` or `Blob` made of one Blob, and a clone share that array. Parts are
  strings, `ArrayBuffer`s, views and Blobs, and anything else becomes a string, but a
  `SharedArrayBuffer` is a `TypeError`. The buffers are read after every part and option was
  converted. `endings: "native"` writes LF. More than 2,147,483,647 bytes are a `RangeError`
  before any are joined, and so is a string part or a `text()` of more than 16 MiB, which native
  converts in one piece. `stream()` gives chunks of at most 65,536 bytes and copies each when it
  is read. A `File`'s `lastModified` defaults to the time of the call.
- **`FormData`.** The constructor takes no arguments (else a `TypeError`). A Blob that is
  appended becomes a `File`, named `blob` unless a file name is given, and only a Blob may come
  with one. Every argument is converted before the entries are looked at, and iteration is live.
  As a body, line ends in names and string values become CRLF, and CR, LF and `"` in names and
  file names are sent as `%0D`, `%0A` and `%22`, so that no name can end its line. The boundary
  is `----dekto-` and a random UUID; when the operating system gives no random bytes, making the
  body throws the `OperationError` of `crypto`.
- **`structuredClone`.** Copies primitives, boxed primitives, arrays (holes and extra
  properties included), plain objects, `Date`, `RegExp`, `Map`, `Set`, the standard `Error`
  types, `DOMException`, `ArrayBuffer` and its views, `Blob` and `File`, however deep, and
  keeps cycles and shared references. An error keeps `message`, `cause` and `stack`, and loses
  other properties. A type is told by the object itself, not by its prototype or tag. A buffer
  in `transfer` is moved without a copy and is detached; a call that throws has moved none.
  Functions, symbols, promises, iterators, weak collections, `SharedArrayBuffer` and the other
  objects of the web globals throw a `DOMException` named `DataCloneError`. Differences from
  the standard: a `Proxy` is read through its traps instead of refused, and a view that ends
  where its resizable buffer ends follows the copy's length. Many small objects take about 15
  times as long as a JSON round trip, because each is asked for its type.
- **`WebSocket`.** The standard's class, on the [private functions](#what-native-guarantees-for-sockets)
  above. An argument that is wrong throws in the constructor. Every other failure is an `error`
  event and a `close` event with code 1006 in a later task, when the code that made the socket has
  set its handlers. Differences from the standard: the second argument can also be an object that
  is not iterable, `{ protocols, headers }`, whose headers are read as `new Headers(headers)` reads
  them; the `error` event has an own `code` and `message`; a message over `MAX_MESSAGE_BYTES`
  (16 MiB) makes `send` throw a `TypeError` with `code: "too_large"` and leaves the socket open; and
  a `SharedArrayBuffer`, or a view of one, is a `TypeError`. `extensions` is always `""`. While the
  code that reads `bufferedAmount` runs, only its own `send` changes it. The session holds a
  socket until its `close` event, so one that the bundle no longer holds still gets its events.
- **`MessageEvent` and `CloseEvent`.** Their constructors convert their arguments as Web IDL says,
  so a library can make its own. There is no `MessagePort`: `source` is always `null` and `ports`
  empty, and an init with any other value for them is a `TypeError`.

## Tasks and ordering

- The runtime runs one task at a time on the JS thread: the initial script, a timer
  callback, an immediate callback, the delivery of one native message, or a
  [refresh script](#refresh-scripts).
- After every task, all pending microtasks (promise jobs) run to completion before the
  next task starts.
- Node events retain EventLog ordering. Service replies, environment snapshots, update
  statuses, HTTP responses and socket events have no ordering fence with node input or commits and may
  overtake queued events.
- Native turns rotate among ready service replies, the quit question, environment, update status, native
  module replies and events, file completions, HTTP arrivals, socket events, a refresh script, and node events, delivering at most one before draining microtasks. Timers and immediates retain
  their outer rotation with native turns. Fatal always takes precedence.
- Immediates run in the order they were queued. Timers run in order of due time, then
  in the order they were scheduled.
- No task source can starve another: a bundle that re-queues an immediate or a 0 ms
  timer forever must not prevent native messages from being delivered, and the reverse.
- An exception that escapes a task or a microtask, and an unhandled promise rejection,
  are reported to native with message and stack. The loop continues. The runner fails
  the session for an exception, not for a rejection: after an unhandled rejection the
  app goes on, with its commits, events and host requests, as React Native's release
  builds do ([Sessions in the runner](#sessions-in-the-runner)). A throw inside a promise
  callback (`.then`, an `async` function) rejects that promise, so it is a rejection.
- `commit` may wait for queue space when the main thread is far behind (backpressure). The main thread never waits on JS.

## Integer-keyed collections in the pinned engine

QuickJS-NG bundled by `rquickjs-sys` 0.14.0 hashes number keys from their float64
bits before masking into power-of-two Map/Set buckets. Nearby small integers
therefore collide heavily; increasing the table size eventually reduces the
collision chains, so the cost is not uniformly quadratic across all sizes.
The live-node index uses decimal string keys internally, preserving numeric event
lookup while releasing entries on destroy. IDs start at 65536, increase without
reuse and may reach the safe-integer limit; an array indexed by lifetime ID would
retain space for retired nodes. Root maps contain only registered windows and
remain numeric. Picker already indexes numeric values by decimal strings in a
separate map from string values (including SameValueZero's equivalence of -0/0).
List and SectionList keys are strings by their public contract, so their
uniqueness checks and diff maps stay string-keyed without any encoding; a caller
that bypasses the types with number keys gets correct results at the slower
number-key cost.

Reproduce the observational measurements with
`cargo test --release -p dekto-js integer_key_ -- --ignored --nocapture`.
The collection probe checks insert/get/delete (Set uses has) at 1k, 10k, 100k and
1M keys, with a five-second cutoff per phase. It prebuilds keys outside timing;
production lookups also pay number-to-string conversion. The emitter probe uses
10k three-node rows matching `scripts/benchmark.mjs`; the window probe reuses the
windowed-list heap harness with 1M source rows and 100k rows of window churn.
These tests report timing without timing assertions and require a release build.
