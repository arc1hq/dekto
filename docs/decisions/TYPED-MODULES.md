# TYPED-MODULES: native modules are typed from Rust, and checked on their worker

## Context

A native module's functions took `NativeValue` arguments and returned `NativeValue`. The
module decoded its own `Arguments` by hand, and the app cast every result it used: the
example wrote `String(text)` around a result it knew was a string and guarded each tick
with `typeof value === "number"`. Nothing told the app that a function name was misspelled,
an argument had the wrong type or a module had changed. Three places could hold the types:
the module's Rust, a TypeScript spec the CLI turns into Rust, or a third schema file both
sides read.

## Decision

The Rust declaration is the only source.

- `dekto-module` has a `Native` trait for each Rust type that crosses, `record!` and
  `string_enum!` for objects and string unions, and `TypedModule`, whose `declare` adds
  each function with typed Rust handlers and each event as an `EventName<T>`. `Typed<M>`
  makes it a `Module`.
- `Typed<M>::call` decodes every argument against its declared type on the module's worker
  before the handler runs, and refuses a mismatch with `invalid_argument` and a path, never
  the value. A record refuses members it does not declare. A result with no JavaScript form
  is `invalid_result`.
- `check_registry` checks the declarations at startup with the other names.
- `dekto-runner --module-types` prints the declarations as JSON (format 1). The CLI checks
  that JSON and renders a `.d.ts` that augments `NativeModuleTypes` of `"@dekto/core"`, so
  `NativeModules.get(name)` returns a `TypedNativeModule`. `dekto dev` writes the file on
  start, `dekto native types [--check]` without a window. The file is committed, and a hash
  of the runner's output in its header decides when it is stale.
- The untyped `Module` trait and `NativeModule.call` stay, unchanged and not deprecated.
  Untyped modules get their function names typed.
- No wire, host interface, line protocol, manifest or `--version --json` change. The JSON
  has its own `format`.

The open questions of the design were settled as: refuse unknown record members; warn, not
refuse, when the runner's module is newer than package.json's minimum (`dekto dev`,
`dekto package`, and `dekto build` from the file's header); commit the generated file;
no proc-macro derive; no typed error reasons; the file at `src/native-modules.d.ts`,
configurable as `"dekto".native.types`; `None` in a result record is `null`; untyped
modules get their function names typed; a stale file at `dekto package` is a warning; no
method-style calls.

## Why

- The author writes Rust anyway, and the declaration is the decoder, so the Rust side cannot
  drift from what is checked. A TypeScript spec would need a type parser in the CLI (which
  may depend on esbuild only) and generated Rust to build. A third schema file could
  disagree with both sides.
- Plain traits and `macro_rules!` need no new dependency: `dekto-module` still depends on
  `thiserror` only, and a proc-macro crate would add `syn` and compile time to every app's
  runner. A derive could come later and expand to the same traits.
- Checking on the worker keeps the schema out of `dekto-js` and the JS thread, and a module
  author's own tests call `Module::call` directly, so the worker would have to check anyway.
  The arguments are already bounded by `Budget::call()`, and decoding moves strings and
  bytes instead of copying them.
- A runner flag keeps a schema of up to about 13 MB off the line protocol, and keeps
  `hello` and `--version --json` in the shape older CLIs read.
- Types cost the bundle nothing: `get` returns the same object, only its signature is
  generic.

## Consequences

- A module's new version may only add: functions, events, optional trailing parameters,
  optional fields of argument records, any field of result-only records, texts of
  argument-only enums. Anything else needs a new module name
  ([native-modules.md](../native-modules.md#versions)).
- A bundle typed against a newer module than its runner has gets `no_module` or
  `invalid_argument` for what is missing, except a result field the runner lacks, which is
  `undefined` without an error. The V > M warning is the only guard there.
- The generated file must be in the app's TypeScript program. `dekto dev` cannot check a
  tsconfig, so the docs and `dekto native init` say so.
- `examples/native` pins the chain: its crate test compares the runner's output with the
  committed `native/module-types.json`, and `packages/dekto-cli/src/examples.test.ts`
  checks that `src/native-modules.d.ts` is the CLI's rendering of that output.
- Left out on purpose: typed error reasons, method-style calls, tuples, data-carrying enums,
  `f32` and `HashMap`, checking in JavaScript, and doc comments carried into the `.d.ts`.
