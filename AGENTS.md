# Tansy: rules for every agent working in this repo

Tansy is an Expo-like framework for native desktop apps. Developers write React and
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
3. **Rust owns the node tree.** `tansy-core` holds it and knows nothing about GPUI or any
   JS engine.
4. **GPUI is named in exactly one crate, `tansy-gpui`.** No GPUI type appears in another
   crate's public or private API.
5. **The JS engine is named in exactly one crate, `tansy-js`.** No `rquickjs` type appears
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
crates/tansy-core     node arena, style and prop schema, op protocol, events
crates/tansy-gpui     the only crate that depends on gpui
crates/tansy-js       the only crate that depends on rquickjs; owns the JS thread
crates/tansy-runner   the binary that wires the crates together, and launches update packages with --update-* (the source a directory or an https:// URL); started with no arguments inside <X>.app it runs the packaged app; `tansy_runner::main(Modules)` is that binary's whole entry, which an app's own runner calls with its native modules (one worker thread per module)
crates/tansy-assets   bounded PNG/JPEG loading for image sources; no UI or JS dependency
crates/tansy-updates  signed update packages (app id, manifest formats 1 and 2, the native modules a format 2 manifest needs, checked against the runner's by the module name rule and MAX_MODULES of tansy-module, path rules, signature and file checks), the update store, launch choice, trying the trial while the app runs (apply_trial), trial verdicts and installs from a local or HTTPS update source; the only crate that names an HTTP or TLS crate (ureq, rustls); its test-support feature signs test packages, lets tests trust a test-only TLS root, and runs a loopback HTTPS test server (`testing::tls`)
crates/tansy-module   engine-neutral values, the Module trait, the Context and Emitter a call gets (events go through an EventSink the host supplies) and the limits native modules are held to; no engine, GPUI or tansy-core dependency
packages/tansy        npm package: components, React reconciler host config
packages/tansy-cli    the `tansy` command: bundler, `tansy dev`, `tansy build`/`keygen`/`publish` for updates, `tansy package` for macOS apps, `tansy notarize` to have Apple notarize one, and `tansy native init`, which writes an app's own runner crate (with `"tansy".native`, `tansy dev` and `tansy package` build that crate with cargo and check its modules); `pnpm build` writes its dist/, with byte copies of the root rust-toolchain.toml, .cargo/config.toml and Cargo.toml in dist/build-settings/ for `tansy native init` outside a checkout
packages/runner-darwin-arm64  the prebuilt macOS runner; `pnpm build:runner` fills its git-ignored bin/
examples/             runnable example apps; examples/native has its own runner crate (native/, a Cargo workspace of its own, committed Cargo.lock)
docs/host.md          embedded JS host functions and scheduling contract
docs/host-apis.md     the host APIs apps import from `tansy`
docs/dev.md           `tansy dev`: what it does, and its line protocol with the runner
docs/ota.md           update package format, limits and verification order
docs/packaging.md     packaged macOS apps: the .app layout, the launch.json the runner reads, --embed for apps that update, signing and notarizing
docs/native-modules.md  native modules: the tansy-module crate, calls, events, errors, updates and the app's own runner's build times
docs/gpui/            GPUI pin, API inventory, test layout, workarounds, component specs
docs/decisions/       decision records, named after the stage ID code comments cite or a short name
scripts/              example bundler, benchmark, and the repository checks `pnpm check` runs
fixtures/reconciler/  golden batches emitted by the real React reconciler
docs/protocol.md      the JS <-> Rust contract; code and this file change together
fixtures/protocol/    op batches used by both the TypeScript and Rust test suites
fixtures/updates/     update packages tansy build + publish wrote, signed with a test-only key (hello, and hello-modules, which needs the native module echo); both suites check them; ed25519.json (keys and signatures with the runner's verdict on each) and sources.json (update sources the runner takes or refuses, by LaunchError), against which both suites check the CLI and the runner
fixtures/packaging/   the launch.json files tansy package writes for fixed configs: without and with updates, and with a minimum window size; both suites check them
packages/tansy-cli/fixtures/stacks/  engine stacks both suites pin; README.md has the capture command
packages/tansy-cli/fixtures/macho/   a release runner's Mach-O header; README.md has the capture command
```

## Quality bar

The bar is strict. Work that does not meet it is sent back.

- `pnpm check` at the repo root must pass before you report. It runs formatting, lints,
  type checks and every test for both languages. It also formats, lints (clippy defaults,
  `-D warnings`) and tests `examples/native/native`, an app's own runner crate with a
  workspace of its own, which the workspace's `cargo` commands do not reach. Its lint and
  test run with `--locked`: when a change to the workspace's crates no longer matches its
  committed Cargo.lock, the check fails; run
  `cargo update --offline --workspace --manifest-path examples/native/native/Cargo.toml` and
  commit the lock with the change. Paste its real final output in your report. Never report
  a check you did not run.
- `pnpm check:repo` (`scripts/check-repo.mjs`, the first step of `pnpm check`) enforces
  docs/code consistency, invariants 4 and 5 by name (and that tansy-gpui's list math,
  `retained::list_{anchor,binding,index,logical,sticky}`, names no GPUI), that only
  tansy-updates names an HTTP or TLS crate (the ureq, rustls, webpki and httparse
  families, and ring in manifests), that crates/tansy-module/Cargo.toml names no engine,
  GPUI or tansy-core crate in any dependency table (gpui*, rquickjs*, tansy-core,
  tansy-gpui, tansy-js), a 2,000-line file-size ratchet, a ratchet on
  tansy-gpui's production test hooks (`#[cfg(test)]` attributes and `test_count!` call
  sites, each under its own ceiling), `#![cfg(test)]` on
  every `tests/*.rs` crate root, and that fixtures state no protocol version except the
  counted version-test files (`FIXTURE_VERSIONS`). Its allowlist,
  `scripts/check-repo.allow.json`, may only shrink; only the manager raises an entry. It
  also reports test helpers copied between test files (report-only).
- **Rust:** edition 2024, toolchain pinned in `rust-toolchain.toml`. Builds take their
  flags from `.cargo/config.toml` (64-byte function alignment,
  [PF-5](docs/decisions/PF-5.md)); never set `RUSTFLAGS`, which replaces them. `cargo fmt`. Clippy
  with `-D warnings` and the workspace lint table (pedantic on). No `unwrap`, `expect`,
  `panic!` or indexing that can panic outside test code (see "Test code may panic"), and
  no `todo!` or `unimplemented!` anywhere. Errors are
  typed enums (`thiserror`), not strings. `unsafe` is forbidden unless a crate needs it,
  and then every block carries a `// SAFETY:` comment that proves the claim. Every public
  item has a doc comment that says what it guarantees. tansy-core's `serde` feature is
  test-only (dev-dependencies and the integration test's `required-features`); a serde
  shim goes in `<module>/wire.rs`, never in the production file.
- **Panics versus invariants:** the no-panic rule is about input. Nothing a JS bundle,
  a file or the network can send may panic. Internal invariants are different: do not
  "handle" a broken invariant by silently skipping work (`if let Some(..)` with no
  else, `filter_map` that drops the impossible case) or by returning an unrelated error.
  Put storage behind a small private type whose methods uphold the invariant, suppress
  `indexing_slicing` there with a narrow `#[expect(.., reason = "…")]` whose reason
  states the invariant, and add `debug_assert!` where a check is cheap.
  For a case the types cannot rule out and no input can reach, `unreachable!("<the
  invariant>")` is the accepted form; its message names the invariant. Prefer a type that
  makes the case unrepresentable when that is small.
- **Test code may panic.** The root `clippy.toml` allows `unwrap`, `expect`, `panic!` and
  indexing inside `#[test]` fns and under a bare `#[cfg(test)]` item only. In tests write
  `.unwrap()`, `.expect("why")` and plain indexing, never `unwrap_or_else(|| unreachable!(..))`
  or an `#[allow]`/`#[expect]` of those lints. Still denied: production code, `cfg(feature = "test-support")`,
  `cfg(any(test, ..))` and `cfg(all(test, ..))` code, examples, benches, and helpers in a
  `tests/*.rs` crate whose root lacks `#![cfg(test)]`. A test module that needs a feature
  is declared with a bare `#[cfg(test)] mod name;` and carries the feature gate as its
  file's inner attribute (`#![cfg(feature = "serde")]`), so clippy still treats it as test
  code.
- **Readability:** descriptive names (no `s`, `p`, `c`, `j`, `n` for anything that lives
  longer than three lines), named fields instead of positional tuples when a type has
  more than one field of the same type, distinct newtypes for distinct index spaces,
  and a blank line between items. `rustfmt` does not format macro bodies; format them
  by hand to the same standard.
- **TypeScript:** `strict` plus `noUncheckedIndexedAccess` and
  `exactOptionalPropertyTypes`. No `any`, no non-null `!`, no `@ts-ignore`. Lint and
  format with `biome check` (format, lints and assists such as import order); `pnpm fix`
  applies them. The `tansy` entry exports components, hooks, host APIs and the types in
  their public signatures, never the wire protocol or a limit; `public-api.test.ts` pins
  the list ([docs/host-apis.md](docs/host-apis.md#what-the-tansy-entry-exports)).
- **Lint suppressions** (`#[allow]`, `#[expect]`, `// biome-ignore` and the like) need a
  one-line reason and must be as narrow as possible. In Rust the reason goes in the
  attribute (`reason = "…"`), and `#[expect]` replaces `#[allow]` where the lint fires in
  every build configuration ([LINT-REASONS](docs/decisions/LINT-REASONS.md)); clippy
  denies a suppression without a reason (`allow_attributes_without_reason`). Never weaken
  a workspace-level lint to make code pass.
- **Tests:** every behaviour you add has a test that fails without it. Test invariants
  and error paths, not only the happy path. Tests must be deterministic: no sleeps as
  synchronisation, no reliance on wall-clock timing.
  - Reuse the shared harnesses instead of copying helpers: `TestWindow`
    (`crates/tansy-gpui/src/tests/support.rs`), `headless::Headless` for a whole app
    session, `headless::Sessions` for replacing one, tansy-runner's `tests/stage.rs` for whole
    processes and its `tests/dev.rs` (`Runner`) for `--dev` over real pipes,
    `crates/tansy-core/tests/integration/support.rs`, `createRealm`
    (`packages/tansy/src/realm.test-helper.ts`), and for fixtures, whose batches state no
    version, `fixture::parse` (`crates/tansy-core/tests/integration/support/fixture.rs`)
    and `readFixture` / `expectGolden` (`packages/tansy/src/fixture.test-helper.ts`).
    For the op emitter, `wire-prop-cases.test-helper.ts` (one case per kind and wire key)
    and `native-node.test-helper.ts` (what core retains for one element).
  - tansy-gpui production code reaches its tests through one-line hooks: work counters
    through `test_count!`, oracle bodies in `<module>/oracle_tests.rs`, and test-only
    accessors in `debug_tests.rs` that return named-field structs
    ([Test hooks](docs/gpui/README.md#test-hooks-in-production-files)).
  - TS test helpers are `*.test-helper.ts` files beside the code they serve; nothing the
    package entry reaches imports one.
  - Test placement, in every crate: a test that needs a module's private items lives in
    `<module>/tests.rs` or `<module>/<topic>_tests.rs`, and a production file holds no
    inline test module over about 150 lines. Every `tests/*.rs` crate root has
    `#![cfg(test)]` among its leading inner attributes (a feature gate may come first).
    Layout: [docs/gpui/README.md](docs/gpui/README.md#test-layout).
    tansy-core has one integration test binary, `tests/integration/main.rs`; a new core
    integration test is a module there, not a new file in `tests/`.
  - A TS limit or wire default that mirrors a Rust constant gets a row in
    `packages/tansy/src/rust-constants.test.ts` in the same change, and the Rust side is a
    named `pub const` ([LIMIT-PINS](docs/decisions/LIMIT-PINS.md)).
- **Comments** explain why, not what. No commented-out code, no placeholder
  implementations, no speculative abstractions for features nobody asked for.
- **Dependencies:** add one only when it earns its place, pin it in the workspace table,
  and say why in your report. Everything the `tansy` npm package imports at runtime ends
  up in every app's JS bundle, is downloaded over the air and is parsed by an
  interpreter at cold start, so its runtime dependencies are React and the reconciler
  only (`tansy-cli` runs in Node on a developer's machine and depends on esbuild only, and
  optionally on its platform's runner package). Validation libraries, test helpers and
  tooling are dev-only and must not be reachable from the package entry point. Every
  bundle-size ceiling is in
  `packages/tansy/src/bundle-budgets.json`: the measured gzip bytes plus max(5 %, 128 B),
  rounded up to 10 B; outgrowing one means editing that file in the same change. Shared
  code is priced by the `minimalApp` budget, a component by the gzip delta it adds, and
  "unused leaves nothing" by the esbuild metafile. Measure with
  `packages/tansy/src/bundle.test-helper.ts`.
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
