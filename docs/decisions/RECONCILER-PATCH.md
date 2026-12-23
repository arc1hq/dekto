# RECONCILER-PATCH: dekto-cli patches react-reconciler 0.34.0 as it bundles it

## Context

React's commit places each new fiber with `commitPlacement`, which calls
`getHostSibling` to find the host node to insert before. That search skips every later
sibling that is still waiting for placement. A run of n siblings placed in one commit
therefore costs n(n+1)/2 steps. That happens when rows are appended to, inserted into,
reordered in or remounted into a parent that is already mounted. On QuickJS-NG,
appending 8,000 rows into an empty mounted View took 1.84 s, against 0.17 s with the fix
below. That breaks AGENTS.md's complexity rule: no operation on the tree may be
quadratic in the number of children of one parent. The earlier List-only fix (rows under
a keyed Fragment, `list.ts`) covers only rows that arrive in an empty List.

Upstream issue [react/react#38232](https://github.com/react/react/issues/38232) reports
this. Pull request [react/react#38333](https://github.com/react/react/pull/38333),
"[Fiber] Reuse the host sibling across a run of placements", fixes it but is not merged.

## Decision

- dekto-cli rewrites react-reconciler 0.34.0's `cjs/react-reconciler.production.js`,
  `.development.js` and `.profiling.js` as it loads them into a bundle. The edit is
  `patchReconciler` in `packages/dekto-cli/src/bundler.ts`, applied by `hostPlugins`,
  which every app build, `dekto dev`, update builds, the example bundles and the test
  realms already go through. `index.js` loads only the production or development
  build. The profiling build is patched too, so that no reachable build is left without
  the patch.
- The patch is #38333's change to `ReactFiberCommitHostEffects.js` and
  `ReactFiberCommitWork.js`, without its feature flag, so it is always on:
  - Two slots, `nextPlacementFiber` and `nextPlacementHostSibling`, sit beside
    `getHostSibling`.
  - `getHostSiblingForPlacement` replaces the three `getHostSibling(finishedWork)` calls
    in `commitPlacement`. It uses the slot when the fiber is the one recorded there.
    Otherwise it searches. When the fiber's next sibling is also placed, it records
    that sibling and the result.
  - `resetHostSiblingCache()` clears both slots on each side of
    `commitMutationEffectsOnFiber` in `flushMutationEffects`, where the built file
    inlines `commitMutationEffects`.
- All inserted code shares a line with the code that follows it, so every line of a
  patched build has the number it has on disk. A bundle's source map holds the patched
  text, so error excerpts show the code that ran, and every file:line still points at
  the right line of the file on disk.
- dekto-cli refuses to build an app whose resolved react-reconciler is not 0.34.0
  (`RECONCILER_PATCH_BASE`). It also refuses a build in which any edit's text occurs a
  different number of times than in 0.34.0. Both are build errors that name this
  record.
- `@dekto/core` keeps `react-reconciler` and `react` as exact-pinned npm dependencies.
  Nothing is vendored.

## Why

`@dekto/core` declares react-reconciler as a plain dependency, and an app's bundle takes the
copy its own install resolves from `@dekto/core`'s location: under pnpm, `@dekto/core`'s own
`node_modules`; under npm, usually a copy hoisted into the app's. (The npm case is
reasoned from how npm installs, not tested.) Either way it is the registry tarball, so a
pnpm `patchedDependencies` entry would fix only this workspace, and published apps would
still get the unpatched copy.

A patched copy vendored into `packages/dekto` would reach apps, but:

- Biome lints and formats every `.js` file outside `node_modules`, `dist` and `target`.
  A 0.34.0 build copied under `packages/dekto` fails `biome check` on formatting and on
  rules such as `noCommaOperator` and `noInnerDeclarations` (tried), and `biome.json` is
  not ours to change.
- The vendored file's `require("scheduler")` does not resolve from `packages/dekto` under
  pnpm's strict layout. `@dekto/core` would need a direct `scheduler` dependency beyond "React
  and the reconciler".
- The repository would carry 1.3 MB of generated code, and its own peer check on `react`
  would be lost.

Every Dekto bundle, by contrast, is already built by dekto-cli's `hostPlugins`, which
already rewrites React's files (absent-global folding). Patching there reaches every
app, whatever its package manager, and needs no new dependency or vendored file. dekto
and dekto-cli already have to come from the same release, so the version check in
dekto-cli is the same rule stated once more.

Cost: `minimalApp` grows by 44 B gzip, and a no-change re-render of 8,000 rows measured
the same with and without the patch (98.3 ms median on QuickJS-NG, interleaved runs).

## What the code must keep doing

- `patchReconciler`'s edits and their counts match 0.34.0's builds exactly. A changed
  build fails the bundle and is never patched in part.
- Patched builds keep their line count.
- The handover is keyed on fiber identity, so a stale slot can only miss. Upstream's
  argument holds: committing a placed fiber inserts nodes only to the left of its next
  sibling, so that sibling's search would find the same instance.

## How to check the patch is applied

- `packages/dekto-cli/src/reconciler-patch.test.ts` is the guard. It checks:
  - `@dekto/core` pins react-reconciler to `RECONCILER_PATCH_BASE`, and the installed copy is
    that version.
  - `@dekto/core`'s react pin is inside the reconciler's peer range.
  - The patch applies to all three installed builds and keeps their lines.
  - A changed build or another release fails.
  - The production and development bundles a real app build emits contain the patched
    functions.
- `packages/dekto/src/placement-steps.test.ts` and `list-placement.test.ts` count
  `getHostSibling`'s steps, using a counter that `host-sibling-steps.test-helper.ts`
  adds at test time. Appends, middle inserts and reversals of 1,000 rows cost one step
  per placed row with the patch, and exactly n(n+1)/2 without it.
- `packages/dekto/src/consecutive-placement.test.ts` ports upstream's
  `ReactDOMConsecutivePlacement-test.js` to Dekto's host config. It covers both builds,
  portals, Activity, Suspense and a seeded differential test against fresh renders.
- By hand: a development bundle (`examples/*/dist/*.development.js`) contains
  `function getHostSiblingForPlacement(`.

## When to drop it

Drop it when a react-reconciler release contains #38333, or an equivalent fix, enabled
in the published builds. Upstream gates it behind `enableHostSiblingCache`, which is
`__EXPERIMENTAL__` in the pull request, so check the stable build's flag, not just the
merge. Then, in one change:

1. Bump `react` and `react-reconciler` in `packages/dekto/package.json`.
2. Delete `patchReconciler`, its edits, `RECONCILER_PATCH_BASE`, the version check and
   the call in `hostPlugins`, and their re-exports in `scripts/bundle.mjs`.
3. Delete `reconciler-patch.test.ts`, and the patched-text branch in `react-maps.test.ts`.
4. Keep `placement-steps.test.ts` and `consecutive-placement.test.ts`, with
   `host-sibling-steps.test-helper.ts` no longer applying the patch. They then check that
   React's own commit is linear.
5. Delete this record, its row in the README, and the citation in `list.ts`. The Fragment
   in `list.ts`'s `renderList` can go too, since rows placed one by one then cost one
   walk.

## On any other reconciler upgrade

A bump without the upstream fix makes every bundle fail with the version error. That is
deliberate. Port the patch to the new builds:

1. Find `getHostSibling`, `commitPlacement` and `flushMutationEffects` in the new
   production, development and profiling builds.
2. Update `RECONCILER_EDITS` and the counts.
3. Set `RECONCILER_PATCH_BASE`.
4. Run the tests above. The step counts show at once whether the handover still fires.

`host-config.test.ts` separately checks that the host config still matches what the
new builds read.
