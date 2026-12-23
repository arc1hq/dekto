---
name: dekto-checks
description: What `pnpm check` runs, how to iterate faster, how to fix each kind of failure, and the self-review to do before reporting. Load when a check fails, before you report work, or when reviewing someone else's change.
---

# Checks and self-review

## What `pnpm check` runs

`pnpm check` runs `scripts/check.mjs`, which starts each step as soon as the steps it
needs have passed and runs the rest side by side:

- Rust tests: `cargo test --workspace --all-features --no-run` builds every test target,
  then the script runs the test binaries three at once, each in its package directory
  with cargo's package variables, as `cargo test` would (`DEKTO_CHECK_TEST_JOBS` changes
  the three). `cargo test --workspace --all-features --doc` runs the doctests.
- Rust lints: `cargo fmt --check`, then clippy three ways: all targets with all features,
  the plain libs, and `dekto-gpui`'s tests without features. Then
  `cargo doc --workspace --no-deps --document-private-items`, with rustdoc lints denied
  in `Cargo.toml`.
- `examples/native/native`: the same fmt, clippy and test steps, with
  `--offline --locked`.
- `check:repo`: crate boundaries (invariants 4 and 5, HTTP/TLS only in `dekto-updates`
  and `dekto-net`, the dependencies of `dekto-module`, `dekto-net`, `dekto-storage`,
  `dekto-fs` and `dekto-thread`), docs/code consistency (links, stage IDs, the Layout
  block in AGENTS.md), a 2,000-line file-size limit, test-hook limits and `NodeMap`/`NodeSet` for node-keyed tables in
  `dekto-gpui`, `#![cfg(test)]` on test crate roots, and fixture versions.
- `notices`: `node scripts/third-party-notices.mjs --check`: the runner package's
  `THIRD-PARTY-NOTICES.txt` still matches `Cargo.lock` and the bundled JS packages.
- TypeScript: `pnpm build` (the example bundles and `dekto-cli`'s `dist/`),
  `biome check --error-on-warnings .`, `lint:directives`, `pnpm -r typecheck`, and
  `vitest run` after the Rust test binaries, whose build links the runners its
  real-runner tests start.

The test build, the lints and docs, and the example each build in their own target
directory (`<target>`, `<target>/lint`, `<target>/native`), so no cargo command waits on
another's lock. The Rust test binaries and then vitest run at full priority; the lints,
docs, the example, typecheck and the other TypeScript checks run beside them at utility
QoS (`taskpolicy -c utility`), mostly on the efficiency cores. Some tests race other
threads or wait with a deadline and fail when starved, so the test suites get the
performance cores to themselves.

The check never stops at the first failure. A step's output is printed when the step
ends, in full if it failed, and saved to `<target>/check-logs/<step>.log`. The summary
lists every step's status and time, and the Rust and TypeScript test totals.

Run it from the repo root with the shared target dir if you have one, for example
`CARGO_TARGET_DIR=/tmp/<your-dir> pnpm check`. Never set `RUSTFLAGS`, which replaces the
`.cargo/config.toml` flags (PF-5).

Debug and test builds carry line tables only (`[profile.dev]` in `Cargo.toml`), so
backtraces show file and line but a debugger shows no local variables. Build with
`CARGO_PROFILE_DEV_DEBUG=true` when you need them.

## When it fails

| Failure                                        | Fix                                                                                                                                                                      |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `examples/native/native` fails with `--locked` | A workspace crate's dependencies changed. Run `cargo update --offline --workspace --manifest-path examples/native/native/Cargo.toml` and include the lock in the change. |
| check:repo file-size limit                     | Split the file along a real seam. Raising the allowlist is the manager's call.                                                                                           |
| check:repo test-hook limit in dekto-gpui       | Move the test code into the module's test file. A count below the limit asks you to lower it, so lower it.                                                               |
| check:repo dekto-gpui node tables              | Key the table with `dekto_core::NodeMap` or `NodeSet`; build it with `default()` or `with_capacity_and_hasher(n, NodeIdState::default())`.                               |
| AGENTS.md Layout                               | Add a one-line entry for the new crate or top-level docs file.                                                                                                           |
| A stage ID cited in code but explained nowhere | Add it to its component doc, a decision record, or the glossary in `docs/decisions/README.md`.                                                                           |
| `notices` | Run `node scripts/third-party-notices.mjs` and commit the file. A crate without a licence text goes into `SETTLED` in the script with its reason; a licence outside `ALLOWED` goes to the manager. |
| A bundle budget                                | Measure, then decide. Shrink the code, or raise the number in `bundle-budgets.json` and give the reason in your report.                                                  |
| A Biome rule                                   | Fix the code. If you think the rule is wrong for this repo, say so in your report; don't change `biome.json` yourself.                                                                     |
| `unfulfilled_lint_expectations`                | The suppression is stale. Remove it.                                                                                                                                     |
| `rust:tests`                                   | Its log names each failing binary with its output. Rerun one with `cargo test -p <crate> --all-features <filter>`.                                                       |
| A test that fails only in the full check       | It is probably starved by the load. Run it alone and under load, and report it; don't weaken the check.                                                                  |

## Faster loops

```sh
node scripts/check.mjs --list                 # every step, its command and what it waits for
node scripts/check.mjs rust:clippy vitest     # some steps, and the steps they need
cargo clippy -p <crate> --no-deps --all-targets --all-features -- -D warnings
cargo test -p <crate> --all-features <filter>
cargo doc -p <crate> --no-deps --document-private-items
node scripts/check-repo.mjs
npx vitest run <path>
pnpm --filter <package> typecheck
```

These are for iterating. Before you report, run the full `pnpm check` once.

## Self-review before you report

Read your own diff as the reviewer will.

- Does each new behaviour have a test that fails without it, and do the error paths
  have tests too?
- Can anything a bundle, file or network sends now panic, hang, or allocate without a
  limit?
- Did you silently skip an impossible case instead of stating the invariant?
- Is any work quadratic in one parent's children?
- Does every suppression carry a reason, sit on the smallest item, and use `expect`
  where it fires everywhere?
- Is there a new limit mirrored in TS without a `rust-constants.test.ts` row?
- Did a protocol change update `docs/protocol.md` and the fixtures?
- Did any file outside your task's paths change?
- Do your comments say why, with no commented-out code and no placeholders?

The report states what you built, the decisions and why, the exact commands with their
real output, and every gap or doubt.
