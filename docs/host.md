# Dekto host interface version 7

This is the contract between the JS engine crate (`dekto-js`) and the JavaScript that
runs inside it (`packages/dekto` and app bundles). `docs/protocol.md` defines the data
that crosses; this file defines the functions it crosses through and the environment a
bundle can rely on. Both sides change together with this file.

Native constructs startup, event and fatal payload fields (including array entries) as own
writable, enumerable and configurable data properties before any documented freezing, so
inherited prototype setters cannot intercept their construction.

## Bundle

- A bundle is one classic script (not an ES module), evaluated once as global code.
- It must not assume Node or a browser. The only globals beyond the ECMAScript standard
  library are the ones listed here. There is no `window`, `document`, `process`,
  `require`, `module` or `navigator`.
- Host interface 7 adds the web globals `Event`, `EventTarget`, `AbortController`,
  `AbortSignal`, `URL`, `URLSearchParams`, `TextEncoder`, `TextDecoder`, `fetch`,
  `Headers`, `Request` and `Response`, which `crates/dekto-js/src/web.js` defines before
  the bundle runs.
- `process.env.NODE_ENV` and similar must be replaced at bundle time.
- `Intl` is absent in the current engine. Do not rely on it.

## `globalThis.__dekto`

A non-writable, non-configurable property. Its own members are non-writable.

| Member        | Signature                                                              | Behaviour                                                                                                                                                                                                                                                                                                                          |
| ------------- | ---------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `startup`     | `Startup` (frozen plain data)                                          | The native startup message: `{ version, roots, environment }`. Roots are already registered.                                                                                                                                                                                                                                       |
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

The exact request is `{ root, title, message?, buttons, level }`.
`level` is `"info" | "warning" | "critical"`; `buttons` has 1–3 exact
`{ text, style? }` objects, with style defaulting to `"default"` or explicitly
`"cancel"` (at most one). Destructive styling is rejected with an explanation.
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
The runner presents each accepted request as a native window-modal sheet through
GPUI's `Window::prompt`; commits and alerts share one ordered command queue, so an
alert never overtakes an earlier commit (`docs/gpui/components/alert.md`, "Ordering"). A JS alert submitted during the native About sheet waits for About to close; closing the window or quitting instead dismisses that waiting alert as `window_closed`.
The public facade is
`Alert.alert` / `Alert.show` (`docs/gpui/components/alert.md`, "JS API").

### Clipboard, Linking and environment (protocol v31)

The full `ServiceHost` additionally declares immutable members:

```ts
clipboard(request: {root: number; op: "get_string"}): Promise<string>;
clipboard(request: {root: number; op: "set_string"; text: string}): Promise<undefined>;
linking(request: {root: number; op: "open_url"; url: string}): Promise<undefined>;
linking(request: {root: number; op: "can_open_url"; url: string}): Promise<boolean>;
getEnvironment(): EnvironmentSnapshot;
listenEnvironment(listener: (snapshot: EnvironmentSnapshot) => void): void;
```

`startup` is exactly `{version, roots, environment}` as specified in protocol.md.
Its nested snapshot/window are frozen own data. Host 3 is a documentation revision;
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
Native turns rotate through Alert, Clipboard, Linking, environment, update status, native
module replies and events (one queue, in the order they were posted) and ordinary events,
skipping sources with nothing pending. At most one source is delivered per native turn,
followed by microtasks, preserving native/timer/immediate fairness. Fatal/shutdown wins and
clears resolvers/results without running JS. Close rejects window_closed while JS is
still active; shutdown may discard that rejection. A request whose session takes no more
work while its window stays rejects stopped. Shared native liveness revokes queued
OS effects before execution. Ordinary node EventLog ordering remains unchanged;
service results and environment samples have no tree revision fence and may overtake
queued node input.

The environment lane retains one latest snapshot independently of EventLog capacity,
including samples between initial capture and JS attachment. Initial native capture
precedes spawn/evaluation. Bounds/appearance publication is throttled to once per 100 ms
with one trailing sample, never driven by paint or JS polling. Rust layout/scrolling
continue immediately. Same-size movement sends nothing; scale-only or appearance-only
changes publish. Stale/equal revisions are ignored; invalid values retain the last good
snapshot. Native admission validates the sole root and all snapshot bounds before
encoding: invalid startup data fails with the typed `StartupEnvironment` error and an
invalid live sample with `Environment`. A native apply failure or window close cancels
the observers and pending work. A JS-side stop (decode, version, heap or engine fatal)
does not cancel them: the runner stops forwarding, dropping each later sample without a
warning, because the stop itself is the reported failure. The engine closes and clears its dedicated slot on fatal, shutdown and runtime exit;
ordered node events never seal environment samples.

getEnvironment reads a frozen JS-thread cache synchronously, without a main-thread
round trip. Delivery replaces the cache even without a listener; listenEnvironment
replaces one callback, owned by the facade module. Non-functions throw `TypeError`.
The cache starts as `startup.environment`; each accepted delivery freezes the own-data
snapshot and window before replacing the cache or invoking the listener. Throwing
listeners use the ordinary task exception policy; the new cache remains available. Environment is eventually current,
not ordered with presses or commits. The public dimensions facade must preserve its
window-object identity across appearance-only changes. fontScale remains 1; screen
geometry is unsupported, and JS forces its own appearance through `setColorScheme`
([App appearance](#app-appearance-host-interface-6)), never by editing a snapshot.
Hooks subscribe only callers; responsive subscriptions should sit outside stable
memoized large List boundaries.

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
module or function listed twice) is the embedder's typed
`RegistryError` before any session exists. `modules` lists them in registration order as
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

The override is the session's. Starting a session in the window (a `dekto dev` reload,
an update replacement) first ends what the running session forced, in the same
main-thread turn that samples the new session's startup environment, so the new bundle
starts following the system and its first render sees the system's scheme, until it
calls `setColorScheme` itself. A replacement the window refuses forces the old scheme
again. Requests of a replaced session do nothing. The wire is unchanged.

### Key-value storage (host interface 7)

Host interface 7 is host interface 6 plus one immutable member, `storage`, which reads
and changes the app's key-value storage, and the web globals ([Bundle](#bundle)). A
runner older than 7 has no `storage` member: the `dekto` facade (`Storage`,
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
  - **Latest** events (`change_text`, image lifecycle, `value_change`, `list_range`, `selection_change`, `split_change`) are keyed by (node, channel). The three image kinds share one `image` channel per node; `change_text` uses `text`; a Slider or Stepper's `value_change` uses `value`; a windowed list View's `list_range` uses `range`; a selectable list View's `selection_change` uses `selection` and charges 8 bytes per range plus the 128-byte entry overhead; a split View's `split_change` uses `split` and charges 24 bytes per pane (`size_of::<SplitPaneSnapshot>()`) plus the entry overhead, at most 6,144 + 128 bytes for 256 panes. A replaced `split_change` simply delivers the newer snapshot; it has no `sync` flag. A post replaces the key's pending value in place unless an ordered event was posted after that value; then it queues a new value behind that event, so the event is delivered after the value it followed. Latest posts are never refused for capacity or the sealed budget. Each value is charged its payload bytes plus 128 (`ENTRY_OVERHEAD_BYTES`); `value_change` and `list_range` have no variable payload and are each charged 128.
  - **Coalescing.** A replacement in place delivers the newer snapshot. For `change_text`, `value_change` and `selection_change` it is a sync reply (`sync: true`) only if both snapshots were, so a reply never hides a native change. Between two ordered events a slider or stepper therefore delivers at most one `value_change`: its newest value and revision.
  - **Slider drags.** `slide_start` and `slide_end` are ordered and carry no value. Because a `slide_end` posted after a `value_change` seals that value in front of it, JS receives the drag's final value before `slide_end` and can report it from the completion callback. A `value_change` posted after `slide_end` (a later key step or range re-snap) is delivered after it.
  - Values after the newest ordered event are capped at `MAX_TAIL_KEYS` (200,000 keys) and `MAX_TAIL_BYTES` (59,674,368 bytes: 16,777,216 text bytes + 200,000 × 128 entry bytes + 100,000 × 128 fixed payload bytes + 262,144 × 8 aggregate selection-range bytes + 100,000 × 24 aggregate split-pane bytes). A node owns at most two latest channels (`range` and `selection` for a windowed selectable list): a TextInput's `text`, an Image's `image`, a Slider or Stepper's `value`, a windowed list View's `range`, or a split View's `split`. A split View cannot carry `list` (`conflict`), so no node owns `split` beside `range` or `selection`, and the key cap stays 2 × 100,000. Each pending `split_change` lists only the split's children as of its post, and native posts again whenever a subscribed split's pane list changes, so the panes of all pending split snapshots number at most `MAX_NODES` (a node has one parent); that is the new 2,400,000-byte term. These caps are a backstop above every tree budget: only a producer that posts for destroyed nodes without retiring them reaches one. A post past one returns `StateFull` and drops that event; debug builds also assert.
  - `Handle::retire(nodes)` discards every pending latest value of those nodes, on all six channels, and frees its budget. Call it with the destroyed, channel-owning nodes of an applied batch (`ChangeSet::retired_channels`, which includes sliders and windowed lists); a destroyed slider's pending `value_change` or windowed list's pending `list_range` is never delivered. It never wakes JS and costs O(1) when no latest value is pending. Values JS already received for a destroyed node are discarded by JS (rule 5).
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
  engine starts and `Started` precedes everything it reports. A load the window refuses
  lets the waiting reports through.
- A session fails when an exception escapes a task or a microtask (in a production bundle
  too an uncaught React render error is one, see Heap exhaustion), when its JS stops
  (decode, version, apply, heap exhaustion, engine failure) or when its engine cannot
  start. An unhandled promise rejection is reported and does not fail it. When the session
  of a process that runs one bundle (`dekto-runner <bundle.js>`) fails, for any of these
  reasons, the window keeps its last frame and says over it "This app stopped because of
  an error." (in the window's own inks;
  [window.md](gpui/components/window.md#stop-notice)). Why is printed to standard error
  only. A batch the window rejects is announced in the main-thread turn that rejected it,
  without waiting for JS, which may never return to take the rejection in; every other
  stop is announced by the JS thread behind the batches it queued before. A shutdown is no
  failure and shows nothing. `dekto-runner --dev` never shows the notice: the command's
  error screen replaces the session.
- A session that fails, or whose engine cannot start, keeps its queue open, so the window
  goes on holding the last frame of the session before (the renderer's 2 s bound starts
  again with each replacement). The failed engine's commits and alerts are dropped and its
  host requests rejected. A first batch that native rejects shows its empty tree at once.
- A JS thread that never ends delays neither a replacement nor a quit. Quit waits only for
  the running session's thread, and then at most 200 ms for native module workers
  ([Native modules](#native-modules-host-interface-5)); an older JS thread, and a module
  still inside a call, end with the process.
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

| Global                                                | Contract                                                                                                                                                                                        |
| ----------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `console.log/info/warn/error/debug`                   | Forwarded to native with a level and one string. Strings pass through; other values are rendered with a simple inspector (primitives, arrays, plain objects, `Error` with stack). Never throws. |
| `setTimeout(fn, ms?, ...args)` / `clearTimeout(id)`   | Standard semantics. Delay is clamped to 0..=2^31−1 ms; NaN becomes zero. Ids are positive integers, unique per runtime.                                                                         |
| `setInterval(fn, ms?, ...args)` / `clearInterval(id)` | Standard semantics; shares the id space with timeouts.                                                                                                                                          |
| `setImmediate(fn, ...args)` / `clearImmediate(id)`    | Runs `fn` as a task, after the current task and its microtasks.                                                                                                                                 |
| `queueMicrotask(fn)`                                  | Standard semantics.                                                                                                                                                                             |
| `performance.now()`                                   | Monotonic milliseconds since the runtime started, with sub-millisecond resolution.                                                                                                              |

Non-function callbacks throw `TypeError`. String callbacks are not evaluated.

## Tasks and ordering

- The runtime runs one task at a time on the JS thread: the initial script, a timer
  callback, an immediate callback, or the delivery of one native message.
- After every task, all pending microtasks (promise jobs) run to completion before the
  next task starts.
- Node events retain EventLog ordering. Service replies, environment snapshots and update
  statuses have no ordering fence with node input or commits and may overtake queued events.
- Native turns rotate among ready service replies, environment, update status, native
  module replies and events, and node events, delivering at most one before draining microtasks. Timers and immediates retain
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
