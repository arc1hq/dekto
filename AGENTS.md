# Dekto: rules for every agent working in this repo

Dekto is an Expo-like framework for native desktop apps. Developers write React and
TypeScript; a JS engine embedded in a Rust binary runs React; GPUI (Zed's UI framework)
draws the result on the GPU. UI and app logic ship as a JS bundle that can update over
the air without a new binary.

## Architecture invariants

These are decisions, not suggestions. If one blocks you, stop and report it instead of
working around it.

1. **JS runs on its own thread.** GPUI owns the main thread. The two sides exchange owned
   data over channels. Nothing in a GPUI render, layout or paint path may call into JS or
   wait on the JS thread.
2. **At most one op batch per React commit.** Render-phase host instances are plain JS
   objects. Native ops are emitted only at commit and sent as a single batch, which Rust
   applies atomically: either the whole batch applies or none of it does. A commit that
   changes no host node or window-level declaration and requests no native effect (such
   as a list scroll) sends nothing.
3. **Rust owns the node tree.** `dekto-core` holds it and knows nothing about GPUI or any
   JS engine.
4. **GPUI is named in exactly one crate, `dekto-gpui`.** No GPUI type appears in another
   crate's public or private API.
5. **The JS engine is named in exactly one crate, `dekto-js`.** No `rquickjs` type appears
   anywhere else.
6. **Input from JS is untrusted.** A malformed or hostile bundle must produce a reported
   error, never a panic, a hang or memory unsafety.
7. **Hover, pressed and focus styles, animation, scrolling and list virtualisation run in
   Rust** from data declared once by JS. No per-frame JS. One bounded exception: a
   virtualised list may ask JS, through coarse and coalesced native range requests (never
   one per frame), to mount rows ahead of the viewport. Scrolling, the layout window and
   placeholder space for unmounted rows stay in Rust and never wait on JS; while JS is
   blocked, rows it has not mounted show as native placeholders.

## Layout

```
crates/dekto-core     node arena, style and prop schema, op protocol, events
crates/dekto-gpui     the only crate that depends on gpui
crates/dekto-js       the only crate that depends on rquickjs; owns the JS thread
crates/dekto-runner   the runner binary; dekto_runner::main(Modules) is the whole entry an app's own runner calls
crates/dekto-assets   bounded PNG/JPEG and TTF/OTF loading for asset sources; depends on dekto-core for font family names, never on GPUI or the JS engine
crates/dekto-updates  signed update packages, the update store, launch choice and trials; with dekto-net, the only crates that name an HTTP or TLS crate
crates/dekto-net      the HTTP client behind `fetch` and the WebSocket client: policy, limits, worker threads and cancellation; no UI or JS dependency; its ureq transport also carries dekto-updates
crates/dekto-module   the Module trait, typed modules (Native, record!, string_enum!, TypedModule), values, Context, Emitter and limits for native modules; no engine, GPUI or dekto-core dependency
crates/dekto-storage  bounded persistent key-value store for apps; no UI, JS or HTTP dependency
crates/dekto-fs       hardened file access shared by assets, updates, storage and the runner; std and rustix only
crates/dekto-thread   worker threads stopped together within one bounded wait, for dekto-net and the runner; std only
packages/dekto        npm package: components, hooks, host APIs, React reconciler host config; packed as dist, compiled from src
packages/dekto-cli    the `dekto` command: bundler, dev, build/keygen/publish, package, notarize, native init
packages/runner-darwin-arm64  the prebuilt macOS runner; `pnpm build:runner` fills its git-ignored bin/
packages/create-dekto  `npm create dekto`: makes a new app from template/; plain JavaScript, no dependencies
examples/             runnable apps; examples/native/native is an app runner crate with its own workspace and Cargo.lock
testbench/            Dekto's own test app: every component in many states, the bundle Rust and TS tests load
docs/protocol.md      the JS <-> Rust contract; code and this file change together
docs/host.md          embedded JS host functions and scheduling contract
docs/host-apis.md     the host APIs apps import from `@dekto/core`
docs/dev.md           `dekto dev` and its line protocol with the runner
docs/ota.md           update package format, limits and verification order
docs/packaging.md     packaged macOS apps, launch.json, signing and notarizing
docs/releasing.md     how a tag becomes the four npm packages: the release workflow, the approval, npm trust
docs/storage.md       app key-value storage: where it lives, limits, file format, repair and crashes
docs/fonts.md         app fonts: the assets/fonts folder rule, face matching, formats, limits, warnings
docs/appearance.md    how an app looks right in Light and Dark: colour names and pairs, which button, fields, focus, selected rows
docs/refs-and-layout.md  refs, focus and autoFocus, scrolling a ScrollView, staying at the end, onLayout, and what to avoid
docs/native-modules.md  native modules: calls, events, errors, updates, build times
docs/gpui/            GPUI pin, API inventory, test layout, workarounds, component specs
docs/decisions/       decision records, named after the stage ID code comments cite
scripts/              bundler, benchmark, the repository checks `pnpm check` runs, and `pnpm pack:release`
fixtures/             golden batches and packages both the TypeScript and Rust suites check
.claude/skills/       how-to guides for agents, indexed below
```

## Skills

Load the one that matches your task before you start. Each is short and specific to this
repo.

- [dekto-rust](.claude/skills/dekto-rust/SKILL.md): writing or reviewing Rust in `crates/`.
- [dekto-typescript](.claude/skills/dekto-typescript/SKILL.md): writing or reviewing
  TypeScript in `packages/` or `examples/`.
- [dekto-testing](.claude/skills/dekto-testing/SKILL.md): adding tests, choosing a
  harness, placing test code.
- [dekto-checks](.claude/skills/dekto-checks/SKILL.md): running checks, fixing a failing
  `pnpm check`, reviewing work before you report it.

## Quality bar

The bar is strict. Work that does not meet it is sent back.

- `pnpm check` at the repo root must pass before you report. Paste its real final output.
  Never report a check you did not run.
- `pnpm check:repo` enforces invariants 4 and 5 by name, crate boundaries, file-size and
  test-hook ceilings and docs/code consistency. Its allowlist,
  `scripts/check-repo.allow.json`, may only shrink; only the manager raises an entry.
- **Rust:** no `unwrap`, `expect`, `panic!` or panicking indexing outside test code, and
  no `todo!` or `unimplemented!` anywhere (clippy enforces both). Builds take their
  flags from `.cargo/config.toml` ([PF-5](docs/decisions/PF-5.md)); never set
  `RUSTFLAGS`, which replaces them. Errors are typed enums (`thiserror`), not strings.
  `unsafe` only where a crate needs it. Every public item's doc comment says what it
  guarantees. dekto-core's `serde` feature is
  test-only; a serde shim goes in `<module>/wire.rs`, never in the production file.
- **Panics versus invariants:** the no-panic rule is about input. Nothing a JS bundle,
  a file or the network can send may panic. A broken internal invariant is not "handled"
  by silently skipping work or returning an unrelated error: put the storage behind a
  small private type that upholds it, with a narrow `#[expect(.., reason = "…")]` that
  states the invariant and a `debug_assert!` where cheap. For a case no input can reach,
  `unreachable!("<the invariant>")` is the accepted form. Prefer a type that makes the
  case unrepresentable.
- **Test code may panic.** `clippy.toml` allows `unwrap`, `expect`, `panic!` and indexing
  inside `#[test]` fns and under a bare `#[cfg(test)]` item only. Write `.unwrap()` there,
  never a suppression. Every `tests/*.rs` crate root carries `#![cfg(test)]`.
- **Readability:** descriptive names (no one-letter names for anything that lives longer
  than three lines), named fields instead of positional tuples of one type, distinct
  newtypes for distinct index spaces. Format macro bodies by hand; `rustfmt` does not.
- **TypeScript:** no `any`, no non-null `!`, no `@ts-ignore`. The `@dekto/core` entry exports
  components, hooks, host APIs and their types, never the wire protocol or a limit
  ([public API](docs/host-apis.md#what-the-dektocore-entry-exports)).
- **Lint suppressions** carry their reason in the attribute and are as narrow as possible
  ([LINT-REASONS](docs/decisions/LINT-REASONS.md)). Never weaken a workspace-level lint
  or a `biome.json` rule to make code pass.
- **Tests:** every behaviour you add has a test that fails without it. Test invariants
  and error paths. Tests are deterministic: no sleeps as synchronisation, no wall-clock
  timing. Reuse the shared harnesses; never copy a helper between test files. A test
  that needs a module's private items lives in `<module>/tests.rs` or
  `<module>/<topic>_tests.rs`; a production file holds no inline test module over about
  150 lines. dekto-core has one integration test binary, `tests/integration/main.rs`.
  TS test helpers are `*.test-helper.ts` files that nothing the package entry reaches
  imports. A TS limit or wire default that mirrors a Rust constant gets a row in
  `rust-constants.test.ts` in the same change
  ([LIMIT-PINS](docs/decisions/LIMIT-PINS.md)).
- **Comments** explain why, not what. No commented-out code, no placeholder
  implementations, no speculative abstractions for features nobody asked for.
- **Dependencies:** add one only when it earns its place, pin it in the workspace table,
  and say why in your report. The `@dekto/core` package's runtime dependencies are React and
  the reconciler only, and every bundle-size ceiling in `bundle-budgets.json` holds.
  `dekto-cli` depends on esbuild and oxc-transform (`dekto dev` only, for Fast
  Refresh), plus its platform's runner package as an optional one. Its build puts
  react-refresh, a devDependency, into `dist/refresh-runtime` with its licence.
- **Complexity:** no operation on the tree may be quadratic in the number of children
  of one parent. Lists with tens of thousands of siblings are a normal workload.
- Keep changes inside the scope you were given. If you find a problem elsewhere, report
  it; do not fix it silently.

## Working rules

- Do not run `git commit`, `git push`, `git reset`, `git checkout --` or `git stash`.
  The manager stages reviewed work; leave the index alone.
- Other agents may be working in sibling directories at the same time. Touch only the
  paths your task names. Shared files (`Cargo.toml` at the root, `pnpm-workspace.yaml`,
  `docs/protocol.md`) may be edited only where your task says so.
- Scratch files, clones and experiments go under a fresh directory in `/tmp`, never in
  the repo.
- Verify external APIs against real source or docs for the pinned version before you
  write against them. GPUI and `react-reconciler` both change quickly and most examples
  online are stale.
- Your final message is your report: what you built, the design decisions and why, the
  exact verification commands and their output, and every known gap or doubt. State
  plainly anything you did not verify.
