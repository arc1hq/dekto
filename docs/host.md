# Tansy host interface version 1

This is the contract between the JS engine crate (`tansy-js`) and the JavaScript that
runs inside it (`packages/tansy` and app bundles). `docs/protocol.md` defines the data
that crosses; this file defines the functions it crosses through and the environment a
bundle can rely on. Both sides change together with this file.

## Bundle

- A bundle is one classic script (not an ES module), evaluated once as global code.
- It must not assume Node or a browser. The only globals beyond the ECMAScript standard
  library are the ones listed here. There is no `window`, `document`, `process`,
  `require`, `module`, `navigator` or `fetch`.
- `process.env.NODE_ENV` and similar must be replaced at bundle time.
- `Intl` is absent in the current engine. Do not rely on it.

## `globalThis.__tansy`

A non-writable, non-configurable property. Its own members are non-writable.

| Member        | Signature                                                              | Behaviour                                                                                                                                                                                                                                                                                                                          |
| ------------- | ---------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `startup`     | `Startup` (frozen plain data)                                          | The native startup message: `{ version, roots }`. Roots are already registered.                                                                                                                                                                                                                                                    |
| `acknowledge` | `(ack: Acknowledgement) => void`                                       | Call exactly once before the first commit, with the protocol version the JS side implements. Throws `Error` if the version differs from `startup.version` or if called twice. A version mismatch stops the session.                                                                                                                |
| `commit`      | `(batch: Batch) => void`                                               | Decodes the batch synchronously and queues it for the main thread. Returns before it is applied. Throws `TypeError` (message names the path and reason) if decoding fails; throws `Error` if called before `acknowledge`, re-entrantly from inside a decode, or after the session has stopped. A decode failure stops the session. |
| `listen`      | `(handlers: { event(e: Event): void; fatal(e: Fatal): void }) => void` | Registers the receivers for native messages, replacing any previous registration. Events that arrive with no listener are dropped.                                                                                                                                                                                                 |

`Fatal` is one of:

| Shape                                                   | Meaning                                                                 |
| ------------------------------------------------------- | ----------------------------------------------------------------------- |
| `{ kind: "apply", error: ApplyError }`                  | The main thread rejected a batch.                                       |
| `{ kind: "decode", message: string }`                   | A `commit` call failed to decode. Delivered after the throw, as a task. |
| `{ kind: "version", expected: number, actual: number }` | `acknowledge` was called with the wrong version.                        |

Once the session has stopped, `commit` always throws and no further events are
delivered. `fatal` is called at most once. Recovery is a fresh runtime.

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
- Default runtime budgets are 128 MiB heap, 512 KiB engine stack, 1,024 queued events and 4 MiB native stack; configured engine stack may not exceed 1 MiB. Engine and installation failures are asynchronous.
- `Handle::event` returns `QueueFull` and drops that event when the native event queue is full; callers choose whether to retry or coalesce.
- The first apply fatal uses a dedicated one-slot channel and bypasses event capacity. Fatal delivery takes priority; later events return `Stopped`, and queued events may be discarded. Duplicate fatals are ignored.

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
- Native messages are delivered in the order the main thread sent them.
- Immediates run in the order they were queued. Timers run in order of due time, then
  in the order they were scheduled.
- No task source can starve another: a bundle that re-queues an immediate or a 0 ms
  timer forever must not prevent native messages from being delivered, and the reverse.
- An exception that escapes a task or a microtask, and an unhandled promise rejection,
  are reported to native with message and stack. The loop continues.
- `commit` may wait for queue space when the main thread is far behind (backpressure). The main thread never waits on JS.
