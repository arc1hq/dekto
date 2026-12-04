---
name: dekto-checks
description: What `pnpm check` runs, how to iterate faster, how to fix each kind of failure, and the self-review to do before reporting. Load when a check fails, before you report work, or when reviewing someone else's change.
---

# Checks and self-review

## What `pnpm check` runs, in order

1. `check:repo`: crate boundaries (invariants 4 and 5, HTTP/TLS only in `dekto-updates`
   and `dekto-net`, the dependencies of `dekto-module`, `dekto-net` and `dekto-storage`),
   docs/code consistency (links, stage IDs, the Layout block in AGENTS.md), a 2,000-line file-size limit, test-hook limits in `dekto-gpui`,
   `#![cfg(test)]` on test crate roots, and fixture versions.
2. `pnpm build`: the example bundles and `dekto-cli`'s `dist/`.
3. `cargo fmt --check`, then clippy three ways: all targets with all features, the plain
   libs, and `dekto-gpui`'s tests without features.
4. `cargo doc --workspace --no-deps --document-private-items`, with rustdoc lints denied
   in `Cargo.toml`.
5. `cargo test --workspace --all-features`.
6. The same fmt, clippy and test steps for `examples/native/native`, with `--locked`.
7. `biome check --error-on-warnings .`, `lint:directives`, `pnpm -r typecheck`, then
   `vitest run`.

Run it from the repo root with the shared target dir if you have one, for example
`CARGO_TARGET_DIR=/tmp/<your-dir> pnpm check`. Never set `RUSTFLAGS`, which replaces the
`.cargo/config.toml` flags (PF-5).

## When it fails

| Failure                                        | Fix                                                                                                                                                                      |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `examples/native/native` fails with `--locked` | A workspace crate's dependencies changed. Run `cargo update --offline --workspace --manifest-path examples/native/native/Cargo.toml` and include the lock in the change. |
| check:repo file-size limit                     | Split the file along a real seam. Raising the allowlist is the manager's call.                                                                                           |
| check:repo test-hook limit in dekto-gpui       | Move the test code into the module's test file. A count below the limit asks you to lower it, so lower it.                                                               |
| AGENTS.md Layout                               | Add a one-line entry for the new crate or top-level docs file.                                                                                                           |
| A stage ID cited in code but explained nowhere | Add it to its component doc, a decision record, or the glossary in `docs/decisions/README.md`.                                                                           |
| A bundle budget                                | Measure, then decide. Shrink the code, or raise the number in `bundle-budgets.json` and give the reason in your report.                                                  |
| A Biome rule                                   | Fix the code. If you think the rule is wrong for this repo, say so in your report; don't change `biome.json` yourself.                                                                     |
| `unfulfilled_lint_expectations`                | The suppression is stale. Remove it.                                                                                                                                     |

## Faster loops

```sh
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
