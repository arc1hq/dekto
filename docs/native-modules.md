# Native modules

A native module is Rust code compiled into the app's own runner. The app's JavaScript calls
its functions and listens to its events through `NativeModules` from `dekto`. Use one when
JavaScript cannot do the job: a system API Dekto does not wrap, a Rust library, or work that
would block the JS thread for long.

A module function is native authority. Every bundle the app runs can call it: today's
bundle, every update package the app installs later, and every npm dependency inside
them. So a module treats its arguments as untrusted. Dekto checks their shape and size
before the module sees them; what they mean (a path, a URL, an id) is the module's to
check. A module that reads files, for example, checks each path against a root it chose.

[`examples/native`](../examples/native) is a whole app built this way: a call with its
result, events from a thread the module owns, a module error, and a panic. Its crate
depends on Dekto's crates by path and commits its own Cargo.lock, which `pnpm check` builds
and tests with `--locked`: when a change to Dekto's crates (a version or a dependency) no
longer matches that lock, the check fails instead of rewriting it. Then run
`cargo update --offline --workspace --manifest-path examples/native/native/Cargo.toml`,
which changes only the entries that no longer match, and commit the lock with the change.

## Quick start

From the app's directory:

```sh
dekto native init --dekto-path <checkout of Dekto>   # or --dekto-git <url> --dekto-rev <rev>
dekto dev
```

`dekto native init` writes the runner crate into `native/` and adds `"dekto".native` to
package.json; its files, flags and what each copied setting is for are in
[dev.md](dev.md#the-apps-own-runner). The crate's `src/main.rs` registers one module,
`greeting` 1, with one function, `hello(name)`:

```rust
fn main() -> ExitCode {
    dekto_runner::main(Modules::new().with(Greeting))
}
```

```json
"dekto": { "native": { "crate": "native", "modules": { "greeting": 1 } } }
```

`crate` is the crate's directory, relative to the app. `modules` names each module the
bundle needs with the oldest version that serves it. When you add a module to the crate,
add it here too: `dekto dev`, `dekto package` and `dekto build` all read this list, and
none of them reads the Rust code.

`dekto dev` and `dekto package` then build the crate with `cargo build --release`
(`buildAppRunner` in `packages/dekto-cli/src/runner.ts`) and use its binary instead of
the stock runner: `dekto dev` runs it, `dekto package` packages it. Before the first load,
`dekto dev` compares `modules` with the runner's `hello` line and refuses a module that is
missing or older, by name. Then it prints the modules the runner has, such as
`Runner modules: greeting 1.` `--runner <path>` and `DEKTO_RUNNER` still win over the crate.
Rust changes need a restart of `dekto dev`; a reload only replaces the bundle.

The crate has its own Cargo workspace, so the lints of Dekto's workspace do not reach it.
It has no `[lints]` table: it gets rustc's and clippy's default lints. Add a table if you
want more.

If `RUSTFLAGS` or `CARGO_ENCODED_RUSTFLAGS` is set when the CLI is about to build a
runner, even to an empty value, cargo uses it instead of the crate's
`.cargo/config.toml`, which aligns every function to 64 bytes
([PF-5](decisions/PF-5.md)). So does a `CARGO_TARGET_<TRIPLE>_RUSTFLAGS` that holds a
flag, when cargo builds for that triple; empty or blank, it leaves the config's flags in
place. The CLI says so in one line, naming each such variable, and builds with your flags;
the runner works, but may paint slower. `CARGO_BUILD_RUSTFLAGS` adds to the config's flags,
so the CLI says nothing of it. The CLI names a target variable whatever its triple, though
only the one for the triple cargo builds for (the host's, `aarch64-apple-darwin` on an
Apple silicon Mac) applies.

## The `dekto-module` crate

`dekto-module` is the one crate a module's author codes against. It depends on
`thiserror` only: no JavaScript engine, no GPUI, no dekto-core.

### Values

```rust
pub enum Value {
    Null,
    Bool(bool),
    Number(Finite),   // f64, never NaN or infinite
    String(String),   // valid UTF-8
    Bytes(Vec<u8>),   // a Uint8Array in JavaScript
    Array(Vec<Value>),
    Object(Map),      // insertion order, distinct keys
}
```

- `Finite::new(f64)` refuses NaN and both infinities (`NonFiniteNumber`). `-0.0` keeps its
  sign, because JavaScript tells `-0` from `0`. Equality is IEEE, so `-0.0 == 0.0`;
  compare `get().to_bits()` to tell them apart. `Finite::from(i32)` and
  `Finite::from(u32)` are exact.
- `Finite::from_safe_integer(i64)` is exact within ±`MAX_SAFE_INTEGER` (2^53 − 1) and
  `None` outside it.
- `Map::insert(key, value)` appends a member. It refuses a key over `MAX_KEY_BYTES`
  (`MapError::KeyTooLong`) and a key already present (`MapError::DuplicateKey`), and then
  leaves the map as it was. The empty key is allowed. `Map::take(key)` removes a member and
  returns its value; the others keep their order and `len()` counts what is left.
  `insert`, `get` and `take` take O(1) amortised time. Two maps are equal when they hold
  equal members in the same order.
- `Value::kind()` names a value's type ("a string", "an array", …) without showing it.
- `Bytes` wraps a `Vec<u8>` as raw bytes for typed modules (a `Uint8Array` in
  JavaScript); a plain `Vec<u8>` is an array of integers there.

`Value` itself has no size or depth bound. A value that crosses between JavaScript and a
module is held to a `Budget`:

- `Budget::call()`, `Budget::result()` and `Budget::event()` bound one call's arguments,
  one result and one event.
- A string or byte array costs its length in bytes; so does an object key, which alone is
  capped at `MAX_KEY_BYTES`. Null, booleans and numbers cost no bytes.
- Each array element, object member and call argument is one entry.
- Each array or object is one level of depth: a scalar is depth 0 and `[]` is depth 1. The
  argument list is not a level.
- `Value::check(&mut budget)` walks a value Rust built through the same charges. It
  refuses a level before it descends into it, so it uses at most `MAX_VALUE_DEPTH` + 1
  stack frames. Dropping, cloning, comparing and formatting a `Value` recurse to its full
  depth, so a module that builds a value nested tens of thousands of levels deep can
  overflow its thread's stack. That aborts the process.

A refusal is a `LimitError`: `TooDeep`, `TooManyEntries`, `TooManyBytes` or `KeyTooLong`,
each with its limit.

### Arguments

A call's arguments arrive as `Arguments`, already checked against `Budget::call()`.
`string(i)`, `number(i)`, `bool(i)`, `bytes(i)`, `array(i)` and `object(i)` return the
typed value or an `invalid_argument` `ModuleError`. The message names the index and the
types and never the value: `argument 0: expected a number, found a string`. `len()`,
`get(i)` and `into_values()` give the raw values.

### The `Module` trait

```rust
pub trait Module: Send + 'static {
    fn name(&self) -> &'static str;
    fn version(&self) -> u32;
    fn functions(&self) -> &[&'static str];
    fn types(&self) -> Option<&ModuleTypes> { None }
    fn call(&mut self, function: &str, arguments: Arguments, context: &Context)
        -> Result<Value, ModuleError>;
}
```

A module is `Send + 'static` because it moves to a thread of its own, and `call` takes
`&mut self` because one module's calls run one at a time. `version` is what package.json's
`modules` and update packages compare against their minimum; a module registered at
version 0 serves none of them, since every minimum is at least 1.

`functions` may lend a list the module owns; the runner copies it once, when it registers
the module. A module that returns a `&'static [&'static str]` compiles unchanged. `types`
is `None` for a module that decodes its own `Arguments`. A typed module returns what it
declares: each function's parameters and result, its events, and the records and enums
they refer to, with its functions exactly `functions()` in the same order.

### Names

Module, function and event names are an ASCII letter, then ASCII letters, digits and `_`,
1 to `MAX_NAME_BYTES` bytes (`validate_name`). A typed module's parameter names, record and
enum names and record keys follow the same rule. Names compare byte for byte, so `files`
and `Files` are two names. `check_registry` refuses more than `MAX_MODULES` modules, a
module that lists more than `MAX_FUNCTIONS` functions, a name that breaks the rule, a module
name used twice and a function listed twice in one module. Two modules may share a function
name.

For a typed module `check_registry` also refuses:

- declared functions that are not exactly `functions()`, in the same order;
- a function with more than `MAX_PARAMETERS` parameters, more than `MAX_EVENTS` events and
  more than `MAX_DEFINITIONS` records and enums;
- more than `MAX_TYPE_NODES` type nodes. Every inline type of a parameter, result, event or
  record field counts one, so `Option<Vec<u32>>` is three; every record field and every
  enum text counts one more;
- an inline type of a parameter, result, event or record field nested deeper than
  `MAX_VALUE_DEPTH` levels, counting the type itself, so `Option<Vec<u32>>` is three
  levels and a record or enum one;
- an integer type whose `min` or `max` is outside ±`MAX_SAFE_INTEGER`, or whose `min` is
  greater than its `max`;
- a ref to a name that is none of the module's records and enums;
- a parameter declared twice in one function, an event twice in one module and a key twice
  in one record;
- two distinct Rust types defined under one name;
- an enum text that is empty, over `MAX_NAME_BYTES` bytes or holds a control character,
  and a text listed twice in one enum. Enum texts need not follow the name rule, so
  `"top-left"` is a valid text.

Each kind of name has its own scope: a function and an event may share a name, and so may
parameters of different functions. `dekto_runner::main` runs the check before it reads the
command line; an invalid registry prints `[fatal]` and the `RegistryError` and exits 1
before any window opens.

### `ModuleError`

`ModuleError::new(code, message)` never panics. The code is 1 to `MAX_ERROR_CODE_BYTES`
bytes of `a` to `z` and `_`; any other code becomes `invalid_error_code` and the message
is kept. A message over `MAX_ERROR_MESSAGE_BYTES` is cut at a character boundary.
`ModuleError::invalid_argument(message)` and `ModuleError::unknown_function()` are the two
fixed codes. JavaScript sees the code as `error.reason` and the message as `error.message`
([Errors](#errors)).

### Limits

Each is a `pub const` in `crates/dekto-module/src/limits.rs`.

| Constant                  | Value    | Bounds                                                                  |
| ------------------------- | -------- | ----------------------------------------------------------------------- |
| `MAX_MODULES`             | 64       | Modules one runner registers                                            |
| `MAX_FUNCTIONS`           | 64       | Functions one module lists                                              |
| `MAX_NAME_BYTES`          | 64       | A module, function or event name                                        |
| `MAX_CALL_BYTES`          | 1 MiB    | String, byte and key bytes of one call's arguments                      |
| `MAX_VALUE_DEPTH`         | 32       | Nesting of arrays and objects in one value                              |
| `MAX_VALUE_ENTRIES`       | 65,536   | Elements, members and arguments in one call, result or event            |
| `MAX_KEY_BYTES`           | 256      | One object key                                                          |
| `MAX_RESULT_BYTES`        | 16 MiB   | String, byte and key bytes of one result                                |
| `MAX_QUEUED_CALLS`        | 32       | Calls waiting for one module's thread, besides the one running          |
| `MAX_PENDING_CALLS`       | 256      | Calls in flight in one JavaScript session                               |
| `MAX_EVENT_BYTES`         | 1 MiB    | String, byte and key bytes of one event's value                         |
| `MAX_QUEUED_EVENTS`       | 256      | Events emitted that JavaScript has not taken yet, per session           |
| `MAX_QUEUED_EVENT_BYTES`  | 8 MiB    | Their bytes together, each event costing its value's bytes and its name |
| `MAX_ERROR_MESSAGE_BYTES` | 4 KiB    | A `ModuleError` message                                                 |
| `MAX_ERROR_CODE_BYTES`    | 64       | A `ModuleError` code                                                    |
| `MAX_PARAMETERS`          | 8        | Parameters of one typed function                                        |
| `MAX_EVENTS`              | 64       | Events one typed module declares                                        |
| `MAX_TYPE_NODES`          | 1,024    | Type nodes in one typed module: each inline type, field and enum text   |
| `MAX_DEFINITIONS`         | 1,024    | Records and enums one typed module declares                             |
| `MAX_SAFE_INTEGER`        | 2^53 − 1 | Typed `i64`, `u64`, `isize` and `usize` values, either sign             |

## Calls

Calls are asynchronous only: `call` returns a Promise and never blocks the JS thread.
There are no synchronous calls, and no module runs on the main thread or the JS thread.

- Each module has one worker thread, `dekto-module-<name>`, with an 8 MiB stack
  (`dekto_runner::modules::Registered::start`). It owns the module and runs its calls one
  at a time, in the order JavaScript made them. A module that wants parallel work starts its
  own threads.
- A module's queue holds `MAX_QUEUED_CALLS` waiting calls besides the one running; one more
  rejects `busy` at once (`dekto_runner::modules::Queue::offer`). One session has at
  most `MAX_PENDING_CALLS` calls in flight across all modules; one more is `busy` too
  (`Session::module` in `crates/dekto-js/src/session/module_calls.rs`). A call is in
  flight until JavaScript takes its reply.
- The runner checks the result against `Budget::result()` on the worker; one over a cap
  rejects `too_large`.
- Modules live for the whole process. Every session calls the same workers: after a
  `dekto dev` reload, after an update replaces the bundle. A reply for a session that has
  ended is dropped. So a module's state outlives the bundle: the example's ticker keeps
  ticking across a reload, and the new bundle asks it whether it runs.

How JavaScript decodes arguments (proxies, getters, `undefined`, typed arrays) is in
[host.md](host.md#native-modules-host-interface-5).

## Events

`dekto_module::Context::emitter()` gives the module an `Emitter`. It is `Clone + Send + Sync`: a module may keep it after the call returns and
use it from any thread, which is how a module sends events on its own.
`emitter.emit(name, value)` never blocks. It returns `Result<(), EmitError>`
(`dekto_module::EmitError`), checked in this order:

- `InvalidName`: the event name breaks the name rule.
- `TooLarge`: the value breaks `Budget::event()`.
- `Full`: the session's queue holds `MAX_QUEUED_EVENTS` events, or this one would take it
  past `MAX_QUEUED_EVENT_BYTES`. JavaScript has not caught up.
- `NoSession`: no session takes events now. That is the case before the first session,
  while a reload or an update replaces the session, after the session's JavaScript has
  stopped, and after quit.

A refused event is dropped, and the module decides what to do next. The example's ticker
drops a tick on `Full` or `NoSession` and keeps counting.

Events and call results share one queue per session, in the order the module posted them.
So an event a module emits before its call returns reaches its listeners before that
call's Promise settles. An event that arrives while no listener is subscribed is dropped.
An emitter follows each replacement: an emit that starts after a reload reaches the new
session.

## Errors

A rejected call carries an own `code`. Three codes are native modules' own:

| Code             | When                                                                                       |
| ---------------- | ------------------------------------------------------------------------------------------ |
| `no_module`      | The runner has no module of that name, or the module no function of that name.             |
| `module_failed`  | The module returned a `ModuleError`; `error.reason` is its code, `error.message` its text. |
| `module_crashed` | The module panicked in this call or an earlier one, or the call's reply was lost.          |

A call can also reject with a code every host service shares: `invalid_argument`,
`too_large`, `busy`, `not_ready`, `reentrant`, `stopped` and `token_exhausted`
([host-apis.md](host-apis.md#concurrency-rates-and-errors)).

The worker runs each call inside `catch_unwind`. A panic rejects that call
`module_crashed`, and every later call to that module rejects `module_crashed` without
running, because its state is unknown (`dekto_runner::modules::work`). The rest
of the app goes on, other modules included. This needs panics to unwind. A crate that sets
`panic = "abort"` in its release profile loses it: a panic in a module then ends the whole
process. The scaffold sets no `panic` key, so it unwinds.

On quit, calls still waiting reject `module_crashed`, and idle workers drop their module.
The quit waits for the workers at most 200 ms; a worker still inside a call is left to end
with the process, and its module is not dropped.

## JavaScript

`NativeModules.get(name)` returns the module or `null`, `call(functionName, ...args)` a
Promise, and `addListener(event, listener)` a remover. Their full contract is in
[host-apis.md](host-apis.md#native-modules). On the stock runner `get` is `null` for every
name, so a bundle can check for a module before it calls one.

## Updates

An update package whose bundle needs native modules states them in its signed manifest:
`dekto build` writes manifest format 2, with `"modules"` copied from
`"dekto".native.modules`, when that list is not empty, and format 1 otherwise
([ota.md](ota.md#the-manifest)). An update cannot add, remove or configure a module; it
can only state what it needs.

A runner refuses a package whose modules it lacks or has older
(`dekto_updates::verify_manifest`):

- an embedded package is a `[fatal]` startup error;
- a stored package is dropped, and the runner falls back as for any package it cannot open;
- the update source's package is not installed.

The stock runner has no modules, so it refuses every format 2 package. A runner from
before format 2 refuses it as a newer format. So an update that calls a new module needs a
new binary first: ship the runner with the module, then the update that uses it.

## Packaging

`dekto package` packages the app's own runner: with `"dekto".native` it builds the crate
as `dekto dev` does and copies that binary into the `.app`. It runs
`<runner> --version --json` first and refuses, by name, a runner that lacks a module
package.json needs or has it older; with `--embed`, the embedded package's modules are
checked the same way ([packaging.md](packaging.md#what-it-reads)). The modules are part of
the one signed executable, so they need no extra entitlement.

## Build times

Measured on 2026-11-30 on an Apple M4 Pro (12 cores: 8 performance, 4 efficiency) with
24 GiB of RAM, macOS 26.5.1 and Rust 1.98.1. The app is `examples/native`: Dekto's runner
and two small modules. Every build ran `--offline` and without a compiler cache
(`RUSTC_WRAPPER` empty).

| What                                                                               | Time             |
| ---------------------------------------------------------------------------------- | ---------------- |
| (a) First release build into an empty target directory (350 crates)                | 1 min 39 s       |
| (b) Rebuild after a change to `src/main.rs` only                                   | 0.9 s to 1.3 s   |
| (c) `dekto dev` start with nothing to rebuild, up to the runner's `hello`          | 0.83 s to 1.08 s |
| (d) First build into a copy of Dekto's release target directory, app outside Dekto | 65 s             |
| (d) The same for `examples/native`, inside the Dekto checkout                      | no reuse         |

(a) is paid once per target directory and set of dependencies: GPUI and the JS engine
built in release. For comparison, `cargo build --release -p dekto-runner` in Dekto's own
workspace took 1 min 43 s for 349 crates (another build overlapped its last 30 s). The binary is 22.9 MB and the target directory
1.0 GB.

(b) recompiles the app's crate and links the binary. `dekto dev` pays it on each start
after a change to the Rust code. Another build was running during (b) and (d).

(c) ran without a window: from the CLI's `Building the app's runner` line, cargo found
nothing to do in about 0.3 s, and the runner then started and wrote `hello` in 0.5 s to
0.8 s. After that `dekto dev` loads the bundle and opens the window, as it does with the
stock runner.

(d) copied Dekto's release target directory with an APFS clone (`cp -cR`, 1.6 s) and built
the app into the copy. For an app outside the Dekto checkout, 342 of the 350 crates were
fresh, every third-party crate among them. Cargo still recompiled Dekto's 7 crates and the
app's own, because it hashes a path dependency by where it sits relative to the workspace
root, and Dekto's crates sit in a different place relative to the app's workspace. Most of
the 65 s is `dekto-js` in release. Another build was running at the same
time, so the number is high. Inside the Dekto checkout, nothing was reused: cargo merges the
crate's `.cargo/config.toml` with the checkout's, so it passes the alignment flag twice. That
changes every crate's hash, and all 350 crates were rebuilt.
