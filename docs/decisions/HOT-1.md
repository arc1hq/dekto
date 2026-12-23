# HOT-1: Fast Refresh runs changed modules again in the running engine, in development only

## Context

A save under `dekto dev` builds one script and replaces the whole session with it: a new
JavaScript engine, and every `useState`, scroll position, focus and open window gone
([dev](../dev.md#what-a-reload-keeps)). Other React toolchains keep that state with Fast
Refresh: they run only the changed modules again, and React swaps the components in place.

React does the swap itself. The development build of react-reconciler holds
`setRefreshHandler` and `scheduleRefresh`, and gives both to
`__REACT_DEVTOOLS_GLOBAL_HOOK__.inject` when the renderer calls `injectIntoDevTools`.
React's refresh runtime (`react-refresh`) provides that hook and calls back through it.
Two things kept them apart in Dekto. Nothing called `injectIntoDevTools`, and dekto-cli's
`hostPlugins` folds the hook to `undefined` in React's files, because the engine has no
such global.

A prototype ran the module registry, the transform and React's refresh on Dekto's real
renderer, in Node and in the unmodified debug runner, where the bundle evaluated later
patches itself. It did not cover the runner, the line protocol or the menu. The figures
below are the prototype's, on one Mac, unless they say otherwise.

## Decision

- **The reconciler's side, which this stage adds.**
  - `renderer.ts` calls `reconciler.injectIntoDevTools()` once, right after it makes the
    reconciler, under `process.env.NODE_ENV !== "production"`.
  - `hostPlugins(devtoolsHook = "undefined")` takes the name that stands in for the hook in
    the reconciler's file. React and the scheduler always get `undefined`: they only report
    their own start to a hook. A build that names none, which is every build today, behaves
    as before.
- **A refreshable build is a list of modules, not one script.** Each module is a function,
  kept by a small registry inside the engine, `__dektoHot`, whose `hook` is the name the
  build passes to `hostPlugins`. A save sends only the modules that changed since the last
  full load. The registry climbs from each to its importers until it reaches a boundary (a
  module that exports only components, or the entry module), runs those modules again and
  lets React's runtime swap the components. React flushes the swap synchronously, so a
  refresh is at most one op batch. A boundary that exports other components than before (one
  more, or another default export) has its importers run too: they hold the old exports and
  would go on showing them.
- **A script counts as a whole or not at all.** The registry builds the new set of modules
  beside the live one and hands React the new components only when every module ran. So a
  script that is incomplete, or a module that throws, leaves the app and its state with the
  code they had.
- **Today's build stays.** The same esbuild bundle is built on every save. It reports every
  error and warning, and says what each import resolves to.
- **oxc-transform 0.161.0 adds React's two refresh calls**, and only that: esbuild still
  compiles TypeScript and JSX. It is a dependency of `dekto-cli` alone and is loaded only by
  `dekto dev`. The prototype ran 0.163.0, then one day old; a build tool is pinned to a
  release at least two weeks old, and `refresh-compile.test.ts` holds what 0.161.0 does.
  `react-refresh` 0.19.0 is a devDependency, embedded into `dekto-cli`'s
  `dist/` with its licence.
- **An ES module compiles in two esbuild steps** with oxc between them, a package's too. In one
  step, esbuild gives a file of a `"type": "module"` package Node's default import, which is
  all of `module.exports`. In a registry every module is required, so `import App from
  "./app"` would get the module and not the component.
- **The linker writes what the bundle means.** `refresh-link.ts` takes what every import means
  from the metafile of today's bundle, so a module gets from `require` what the bundle gives
  it. One case needs the registry's help: the default import that a Node ES module (`.mts`,
  `.mjs`, or the nearest package.json says `"type": "module"`) has of a CommonJS module is all
  of `module.exports`. The graph names those specifiers as `nodeImports`, and the registry
  hands out a copy of the exports whose `default` is the exports themselves, as esbuild's
  `__toESM(x, 1)` does. A script is strict exactly if the bundle is.
- **A full reload is the answer whenever a refresh is not safe**, and the terminal says why:
  a module that begins to export something else than components, a change in `@dekto/core`,
  `node_modules`, `assets`, package.json or tsconfig.json, a `// @refresh reload` comment,
  no answer in time, or too many patches in one session. `// @refresh reset` remounts a
  file's components. An app that uses what a bundle has and a module by itself cannot have
  runs as its bundle and never refreshes: a `data:` URL, a file imported as another type than
  its name says, or a file that both imports and requires a module when the bundle gives it
  two different things.
- **The registry undoes module-scope side effects it knows**: timers (`setTimeout`,
  `setInterval`), and listeners of Dekto's own facades. They belong to the module that was
  running when they started. They end when a script that replaced or dropped that module
  counts, before React swaps the components; those of a script that is dropped end with it.
  The registry does so from outside; the facades themselves do not change. A socket or a
  store opened at module scope is not undone.
- **Errors.** A build error leaves the running app and its state on screen. A run-time error
  goes to the error screen as before, and the next good save is a full load.
- **"Refreshed …" is said once the new code has run.** The answer to a patch comes before what
  its tasks throw, and React throws a render error it cannot give to a boundary from a task. So a
  second script, the settle script, queues a task and answers `settled` when that one has run.
  Tasks run in the order they were queued, so every one of the patch has run by then too. The
  command waits 2 seconds for all of it, then loads the app again. The header comment of
  `packages/dekto-cli/src/session.ts` has the rest of the rule.
- **The line protocol stays 1.** The runner states `"refresh":1` in `hello`. Neither the wire
  protocol nor the host interface changes for this, and only a `--dev` runner accepts a
  refresh.
- **A `Develop` menu with `Reload`**, Cmd-R, under `dekto dev` only. An app whose own menu
  declares Cmd-R keeps it, and `Reload` then shows no shortcut.
- **On by default**, with `--no-fast-refresh` and `"dekto": { "fastRefresh": false }` to turn
  it off.

## Why

**Why a registry.** Evaluating the whole rebuilt script again while keeping module instances
was built first and rejected: esbuild's script has no boundary between ES modules, so every
module must be forced to CommonJS and import errors are lost, and each save sends 1.4 to
1.8 MB. Patches are 31 to 57 KB. Reading hooks from a function's text needs no transform, but
components that are not exported would lose their state, which is all of a one-file app.

**Why a guarded line and not a development-only module.** esbuild folds
`process.env.NODE_ENV` and drops the statement, so no production bundle holds any code of
it. Production is what ships over the air, and `minimalApp` prices every byte of it.

The statement can still move the short names of a production bundle. The minimal app and
all five examples come out byte for byte the same with and without the line. An app that
also uses `Storage` or `Toolbar` gets some other names: the length is the same, the bundle
is identical when names are kept, and what the budget tests measure moved by at most 5
bytes of gzip. The likely reason is that esbuild hands out short names by how often each
letter occurs in the sources, dropped statements included; then any edit of a source file
can do the same. That is inferred from the bundles, not read in esbuild. In the prototype a
line in each listener facade changed production bytes by 3 to 4 bytes of gzip, which may be
the same effect; nobody looked. The registry wraps the facades from outside either way, so
`packages/dekto` has one line for all of this.

**Why the hook's name is a parameter.** A bundle that assigned a real
`__REACT_DEVTOOLS_GLOBAL_HOOK__` would show it to React, the scheduler and app code as well.
A name that only the reconciler's file reads reaches the one reader that needs it, and every
other build keeps the folding it has.

**Cost.** A development bundle grows by 47 bytes (20 to 22 bytes of gzip in counter, stall
and gallery, measured on this change). With a hook present React also records which fibers
scheduled an update; the prototype's load times showed no difference beyond noise.

## What the code must keep doing

- No code of the `injectIntoDevTools` line is in a production bundle.
  `packages/dekto-cli/src/bundler.test.ts` builds the minimal app, counter and gallery with
  and without the line, minified but with names kept, and compares the bytes; a build with
  the call unguarded shows that the comparison can fail. The bundles as they ship are not
  compared: they were until ctl-6, when an edit that had nothing to do with the line moved
  the short names. Source maps are not compared either: a map holds the text of
  `renderer.ts`.
- The named hook exists before the reconciler's module runs. The reconciler reads it as it
  loads, so a member of a missing global throws there.
- Only the reconciler's file reads it. The same test file runs a refresh through a named hook,
  checks that state is kept and that one batch is sent, and that a build that names no hook
  reaches none.
- A production build never names a hook.
- The registry (`packages/dekto-cli/src/refresh-runtime/`) keeps the full script's code of every
  module of the app: a save that takes an edit back sends nothing for that file.
- A patch has the code of every module that is not as it was in the last full load, and no
  other, and names that load. It is sent without code too: an edit that was taken back, or an
  import that means another module now, is a change that only the graph tells.
- `refresh-link.test.ts` runs apps as the bundle and as a full script and compares what they
  log, and what every example draws. A new esbuild may change what `moduleFiles` and
  `refreshBuild` read of the metafile (`original`, `with`, `format`, `<runtime>`); those tests
  say so.
- The command keeps a patch on disk, and its map, for as long as a module runs with the code it
  brought. `ownersAfter` in `packages/dekto-cli/src/bundle-files.ts` says which patches those are,
  by the rules of `draftOf` in the registry. `refresh-errors.test.ts` runs both over the same saves
  and compares, so a change to one needs the other.
- The facades of `@dekto/core` that take a listener are plain objects whose methods can be replaced,
  and each has a row in `refresh-runtime/effects.ts`. `refresh-effects.test.ts` reads the
  types of every export of `@dekto/core` and fails if one has no row.
- A react-reconciler upgrade checks that `injectIntoDevTools` still passes
  `setRefreshHandler` and `scheduleRefresh`.

## Consequences

- Units: hot-1 (this record, the line and the name), hot-2a and hot-2b (the registry and its
  cleanup), hot-3 (compiling one file), hot-4a and hot-4b (linking, and errors over several
  scripts), hot-5 (the engine), hot-6a and hot-6b (the runner and the line protocol), hot-7a
  and hot-7b (the command's rules, its wiring and the guide), hot-8 (the `Develop` menu),
  hot-9 (a [strip](../dev.md#the-strip-over-the-app) over the running app while the build
  fails), hot-10 (measurements). Saves refresh since hot-7b.
- A development bundle differs more from a production one than before: nothing is
  tree-shaken, and modules run in `require` order. `--no-fast-refresh` gives the old shape
  back.
- A refresh can look right and be stale, for example when a module that did not run again
  cached a value. Reload is the answer.
- Old code stays referenced by React's component families: the prototype's process grew 7 to
  8 KB per refresh.
- Not in this version: an `import.meta.hot` API, keeping state across a run-time error, and
  React DevTools.
