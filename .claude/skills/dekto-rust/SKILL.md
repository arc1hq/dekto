---
name: dekto-rust
description: How to write Rust in Dekto's crates. Load before writing, changing or reviewing any .rs file under crates/ or examples/native/native.
---

# Writing Rust in Dekto

AGENTS.md holds the rules. This skill covers how to meet them in this codebase. Clippy
(pedantic plus the workspace table in `Cargo.toml`) and `cargo doc` already reject a lot,
so the points below are the ones no tool catches.

## Put the code in the right crate

- GPUI types live only in `dekto-gpui`, `rquickjs` only in `dekto-js`, HTTP and TLS only in
  `dekto-updates` and `dekto-net`. `dekto-core` knows neither GPUI nor the engine.
  `dekto-module` depends on none of them, `dekto-net` on no UI or JS crate, and
  `dekto-storage` on none of them, `dekto-core` or an HTTP crate. `pnpm check:repo` fails
  on a name in the wrong crate.
- `dekto-gpui`'s list math (`retained::list_{anchor,binding,index,logical,sticky}`) names
  no GPUI either. Keep pure logic there so it can be tested without a window.
- Nothing in a GPUI render, layout or paint path calls into JS or waits on the JS thread.
  Exchange owned data over channels. On the GPUI side, receive in a task on GPUI's
  executor (`recv().await`) or with `try_recv`. Never block the main thread on a receive.

## Input or invariant?

Ask where the value came from before you choose how to fail.

| The value came from                                 | Do this                                                                                                                                                                                         |
| --------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A JS bundle, a file, the network, an update package | Validate where it enters. Return a typed `thiserror` enum (see `dekto-core/src/alert.rs`). Never panic, never loop without a bound.                                                             |
| Your own code, proven by construction               | Keep it behind a small private type. Index with a narrow `#[expect(clippy::indexing_slicing, reason = "<the invariant>")]`, as in `retained/list_logical.rs`. Add a `debug_assert!` when cheap. |
| A case the types allow but nothing can reach        | `unreachable!("<the invariant>")`, or change the type so the case cannot exist.                                                                                                                 |

Patterns that hide a broken invariant and get sent back:

- `if let Some(x) = map.get(id) { … }` with no `else`, when the id must exist.
- `filter_map` or `flatten` that drops the impossible case.
- `.unwrap_or_default()` or `.ok()` that turns a bug into a quiet default.

Hazards for untrusted input:

- `&text[..offset]` panics off a char boundary, and `indexing_slicing` does not flag `str`
  slicing on the pinned toolchain. Check `is_char_boundary`, or state in a comment why
  the offset is a boundary.
- `x as u32` truncates silently. Convert untrusted numbers with `u32::try_from` and
  report the error.
- Bound every count or size from input by a named limit (the crates use `pub const
  MAX_*`), and check it before the allocation it controls.

## Types

- Use a newtype for each index space: `RegionIndex` and `ScrollerIndex` in
  `retained/hit.rs`, `BandIndex` and `DividerIndex` in `retained/split.rs`. A `usize` that
  could mean either is a bug waiting to happen.
- Use named fields, not tuples, when two fields share a type. Use an enum, not two
  `bool`s that have an illegal combination.
- Make illegal states unrepresentable when the type stays small. That beats a runtime
  check.

## Performance

- Nothing on the tree may be quadratic in one parent's children, and 10,000+ siblings is
  normal. Watch for `Vec::insert`/`remove` at an index inside a loop over siblings,
  `iter().position()` per child, and rebuilding a sibling list per change.
- Don't hold a lock across a channel send, a call into another subsystem or a long loop.
  Take what you need and drop the guard.
- `dekto-gpui`'s paint loop is codegen-sensitive ([PF-1](../../../docs/decisions/PF-1.md),
  [PF-4](../../../docs/decisions/PF-4.md), [PF-5](../../../docs/decisions/PF-5.md)). Don't
  refactor `retained/paint*` for style. A change there needs release timings from
  `render_timing` ([how](../../../docs/gpui/README.md#render_timing)) and, for inlining
  questions, `crates/dekto-gpui/scripts/paint-codegen.sh`.
- In hot paths, reuse buffers instead of allocating per frame. Never call `format!` per
  node or per frame.

## Docs and comments

- A public item's doc says what it guarantees: its bounds, units, error cases, and what
  happens on `None`. Add an `# Errors` section on every fallible public fn.
- Doc links must resolve. `cargo doc` in `pnpm check` denies broken links, public docs
  that link private items, and stray `<tags>`, so wrap them in backticks.
- Comments explain why. When code relies on a decision record, cite it by stage ID, like
  `(PF-2)`.

## Suppressions and unsafe

- `#[expect(lint, reason = "…")]` when the lint fires in every configuration.
  `#[allow(lint, reason = "…")]` only when it fires in some (target-dependent casts,
  macro expansions). See [LINT-REASONS](../../../docs/decisions/LINT-REASONS.md).
- Put the attribute on the smallest item: a statement or fn, never a module or crate.
- Every `unsafe` block carries a `// SAFETY:` comment that proves the claim (clippy
  enforces this). Prefer one unsafe operation per block, so each comment proves one
  claim.

## Fast loop

The `pnpm check` command is the gate. While iterating, lint one crate alone:

```sh
cargo clippy -p dekto-core --no-deps --all-targets --all-features -- -D warnings
cargo test -p dekto-core --all-features <filter>
```

`-p dekto-runner` without `--no-deps` also lints `dekto-gpui`, since it depends on it.
