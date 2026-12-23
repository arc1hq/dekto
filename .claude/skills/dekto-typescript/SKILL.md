---
name: dekto-typescript
description: How to write TypeScript in Dekto's packages and examples. Load before writing, changing or reviewing .ts/.tsx under packages/ or examples/, including the reconciler, components and dekto-cli.
---

# Writing TypeScript in Dekto

## Know where the code runs

- `packages/dekto` ends up in every app's JS bundle. The bundle downloads over the air,
  and QuickJS-NG parses it at cold start, so every byte and every per-commit allocation
  costs real time. Its runtime dependencies are React and the reconciler only.
- `packages/dekto-cli` runs in Node 24 on a developer's machine. It depends on
  esbuild and oxc-transform (`dekto dev` only, for Fast Refresh), plus its platform's runner
  package as an optional one. Its tsconfig sets
  `erasableSyntaxOnly`, which rules out `enum`, `namespace` and parameter properties.
- Validation libraries, test helpers and tooling are dev-only. Nothing the package
  entry reaches may import them.

## Bundle size

- Every ceiling is in `packages/dekto/src/bundle-budgets.json`. Each one is the measured
  gzip bytes plus max(5 %, 128 B), rounded up to 10 B. If a change outgrows one, edit
  that file in the same change and say why in your report.
- `minimalApp` prices shared code, which every app pays for. Prefer code in the
  component's own module, so that an app which never uses the component pays nothing.
  The esbuild metafile checks "unused leaves nothing".
- Measure with `packages/dekto/src/bundle.test-helper.ts`. Don't trust a guess.

## Reconciler and wire

- Invariant 2 holds here. Render-phase host instances are plain JS objects. Nothing
  calls native code during render. Ops go out once, at commit, as one batch. A commit
  that changes nothing sends nothing.
- `op-emitter.ts` maps every wire prop by hand, in up to four places
  ([EMITTER-PROPS](../../../docs/decisions/EMITTER-PROPS.md)). Don't replace it with a
  table, which measured 1.16x to 1.37x slower on QuickJS-NG. Add each new prop's case
  to `wire-prop-cases.test-helper.ts`.
- A limit or wire default that mirrors a Rust constant gets a row in
  `rust-constants.test.ts` ([LIMIT-PINS](../../../docs/decisions/LIMIT-PINS.md)). The Rust
  side is a named `pub const`.
- `docs/protocol.md` and the code change together.

## Types

The compiler runs `strict` with `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`
and `verbatimModuleSyntax`. Biome bans `any`, `!` and `@ts-ignore`.

- An indexed read is `T | undefined`. Handle the `undefined` with a guard, `.at()` plus a
  check, or a loop over the values. Never cast it away.
- For an optional property, omit the key instead of writing `undefined`:
  `...(label === undefined ? {} : { label })`.
- Model variants as discriminated unions. Make switches exhaustive by returning from
  every case (`noImplicitReturns` catches a gap), or by binding the leftover to `never`
  in the default branch, as `modal.ts` does: `const unknown: never = animation;`.
- Mark public types `readonly`, and their arrays `readonly T[]`.
- Use `import type` for type-only imports.
- Cast only at a validated boundary, and with `satisfies` where that is enough. A cast
  that silences an error hides a bug.

## Async

- No floating promises (Biome checks). `await` or return the promise. When a promise is
  deliberately detached, write `void promise` and say why in a comment if it isn't
  obvious.
- Reject with an `Error`, never a string.

## Public API

The `@dekto/core` entry exports components, hooks, host APIs and the types in their signatures,
never the wire protocol or a limit. `public-api.test.ts` pins the list, and
[docs/host-apis.md](../../../docs/host-apis.md#what-the-dektocore-entry-exports) documents it.

## Fast loop

```sh
pnpm --filter @dekto/core typecheck
npx vitest run packages/dekto/src/<file>.test.ts
pnpm fix                         # cargo fmt + biome check --write
npx biome check --error-on-warnings .
```
