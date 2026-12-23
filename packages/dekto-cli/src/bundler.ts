import { readFile } from "node:fs/promises";
import { basename, dirname, join, relative } from "node:path";
import { type BuildOptions, type BuildResult, build, transform } from "esbuild";

// `scripts/bundle.mjs` runs this file without a build step, so it imports no sibling
// module and uses only types Node can strip.

/** The only react-reconciler release `patchReconciler` applies to. */
export const RECONCILER_PATCH_BASE = "0.34.0";

/** The reconciler builds `patchReconciler` rewrites; `index.js` loads one of the first two. */
const RECONCILER_BUILD =
  /[/\\]react-reconciler[/\\]cjs[/\\]react-reconciler\.(?:production|development|profiling)\.js$/;

const PATCH_RECORD = "docs/decisions/RECONCILER-PATCH.md";

// Upstream react/react#38333, which fixes react/react#38232: every placed fiber searched
// past all later siblings still waiting for placement, so a run of n placements cost
// n(n+1)/2 steps. A placed fiber whose next sibling is also placed hands its host
// sibling over to it, keyed on that fiber, so anything that commits in between can only
// miss, never give a wrong answer. Upstream's feature flag is dropped: always on.
// Each inserted piece shares a line with the code after it, so every line of the patched
// build has the number it has on disk, and stack frames point into the file as it is.
const HOST_SIBLING_CACHE =
  "/* Dekto: react/react#38333 */ " +
  "var nextPlacementFiber = null, nextPlacementHostSibling = null; " +
  "function resetHostSiblingCache() { nextPlacementFiber = null; nextPlacementHostSibling = null; } " +
  "function getHostSiblingForPlacement(fiber) { " +
  "var before = fiber === nextPlacementFiber ? nextPlacementHostSibling : getHostSibling(fiber); " +
  // 2 is the Placement flag, as getHostSibling itself tests it.
  "var sibling = fiber.sibling; " +
  "if (null !== sibling && sibling.flags & 2) { nextPlacementFiber = sibling; nextPlacementHostSibling = before; } " +
  "else { nextPlacementFiber = null; nextPlacementHostSibling = null; } " +
  "return before; } ";

/** Each edit: the exact text, how often each build holds it, and what replaces each. */
const RECONCILER_EDITS: readonly {
  readonly find: string;
  readonly count: number;
  readonly replace: string;
}[] = [
  // The three host-parent cases of commitPlacement.
  {
    find: "getHostSibling(finishedWork)",
    count: 3,
    replace: "getHostSiblingForPlacement(finishedWork)",
  },
  {
    find: "function insertOrAppendPlacementNodeIntoContainer(",
    count: 1,
    replace: `${HOST_SIBLING_CACHE}function insertOrAppendPlacementNodeIntoContainer(`,
  },
  // commitMutationEffects, inlined into flushMutationEffects. The first reset drops what a
  // commit that threw before its last placement left; the second lets go of a fiber
  // whose placement never ran.
  {
    find: "commitMutationEffectsOnFiber(finishedWork, root, lanes),",
    count: 1,
    replace:
      "resetHostSiblingCache(), commitMutationEffectsOnFiber(finishedWork, root, lanes), resetHostSiblingCache(),",
  },
];

/**
 * Applies Dekto's commit-phase patch to one react-reconciler 0.34.0 build
 * ({@link RECONCILER_PATCH_BASE}). The result has as many lines as `source`, each with
 * the number it has there. Throws, changing nothing, unless every edit finds its text
 * exactly as often as 0.34.0's builds hold it, so a changed build fails the bundle.
 */
export function patchReconciler(source: string): string {
  let patched = source;
  for (const { find, count, replace } of RECONCILER_EDITS) {
    const parts = patched.split(find);
    if (parts.length !== count + 1)
      throw new Error(
        `react-reconciler holds "${find}" ${parts.length - 1} times, not ${count}: Dekto's patch is for react-reconciler ${RECONCILER_PATCH_BASE} (${PATCH_RECORD})`,
      );
    patched = parts.join(replace);
  }
  return patched;
}

/** Reads the build's package.json and patches the build, or throws if it is not 0.34.0. */
async function patchedReconciler(path: string, source: string) {
  const manifest = join(dirname(dirname(path)), "package.json");
  const { version }: { version?: unknown } = JSON.parse(
    await readFile(manifest, "utf8"),
  );
  if (version !== RECONCILER_PATCH_BASE)
    throw new Error(
      `${manifest}: react-reconciler ${version}, but Dekto's patch is for ${RECONCILER_PATCH_BASE}; install @dekto/core and dekto-cli of the same release (${PATCH_RECORD})`,
    );
  return patchReconciler(source);
}

/** Resolve optional browser/debug probes at build time; the host has none. */
export function hostDefines(production: boolean): Record<string, string> {
  return {
    "process.env.NODE_ENV": JSON.stringify(
      production ? "production" : "development",
    ),
  };
}

/**
 * Scope absent-global folding to the pinned dependency sources, preserving app names, and
 * patch the reconciler builds (`patchReconciler`). Frames in them map to the files' lines
 * as they are on disk.
 *
 * `devtoolsHook` is the global, or a member of one, that a reconciler build reads as
 * `__REACT_DEVTOOLS_GLOBAL_HOOK__` (docs/decisions/HOT-1.md). By default there is none. A
 * named one must exist before the reconciler's module runs, which reads it as it loads.
 * React and the scheduler, which only report their own start to it, never see it.
 */
export function hostPlugins(
  devtoolsHook = "undefined",
): NonNullable<BuildOptions["plugins"]> {
  return [
    {
      name: "dekto-react-probes",
      setup(builder) {
        // esbuild asks for every file again on every rebuild, and React changes in none.
        const folded = new Map<string, { source: string; contents: string }>();
        builder.onLoad(
          {
            filter:
              /[/\\](react|react-reconciler|scheduler)[/\\]cjs[/\\].*\.js$/,
          },
          async ({ path }) => {
            const source = await readFile(path, "utf8");
            const known = folded.get(path);
            if (known?.source === source)
              return { contents: known.contents, loader: "js" };
            const reconciler = RECONCILER_BUILD.test(path);
            const input = reconciler
              ? await patchedReconciler(path, source)
              : source;
            const { code: contents } = await transform(input, {
              loader: "js",
              // The output has other lines than the file; esbuild reads this map into its own.
              // The name is relative to the file's own directory.
              sourcemap: "inline",
              sourcefile: basename(path),
              define: {
                // React/reconciler reportGlobalError: absent window skips ErrorEvent dispatch.
                window: "undefined",
                // reportGlobalError falls back to console.error without reportError.
                reportError: "undefined",
                // Reconciler AbortControllerLocal uses its built-in signal fallback.
                AbortController: "undefined",
                // React and scheduler module start/stop are skipped, and so is reconciler DevTools
                // injection unless the build names a hook.
                __REACT_DEVTOOLS_GLOBAL_HOOK__: reconciler
                  ? devtoolsHook
                  : "undefined",
                // warnIfUpdatesNotWrappedWithActDEV: absent flag disables act warnings.
                IS_REACT_ACT_ENVIRONMENT: "false",
              },
            });
            // Without folding, the Proxy bare realm records each absent-global typeof
            // probe. All branches above match native absence; app identifiers are untouched.
            folded.set(path, { source, contents });
            return { contents, loader: "js" };
          },
        );
      },
    },
  ];
}

/**
 * The absolute `path` as an entry point of a build that runs in `directory` (`absWorkingDir`).
 * esbuild takes an entry point with a `*` for a pattern and has no way to escape one. Named
 * from there, a file is free of those in the directories above.
 */
export function entryPointFrom(directory: string, path: string): string {
  return path.includes("*") ? `./${relative(directory, path)}` : path;
}

/** Where a bundle comes from, where it goes and which React it carries. */
export interface BundleOptions {
  readonly entry: string;
  readonly outfile: string;
  readonly production?: boolean;
  readonly write?: boolean;
}

/** The one description of an app bundle, shared by one-off builds and `dekto dev`. */
export function bundleOptions({
  entry,
  outfile,
  production = true,
  write = true,
}: BundleOptions) {
  return {
    entryPoints: [entry],
    outfile,
    bundle: true,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    // QuickJS-NG closes an iterator whose `next()` failed, which the standard forbids: it calls
    // `return()`, and a stream's then rejects with nobody to hear it. When the loop's body
    // throws, it does not wait for `return()`. esbuild writes the loop out, and correctly.
    supported: { "for-await": false },
    sourcemap: "external",
    minify: production,
    jsx: "automatic",
    conditions: ["default"],
    // Many npm packages name their code only here, and esbuild reads neither for a neutral
    // platform. Not `browser`: what it names may need a DOM.
    mainFields: ["module", "main"],
    define: hostDefines(production),
    plugins: hostPlugins(),
    write,
  } satisfies BuildOptions;
}

/** Reusable classic-script build for the embedded host, with no platform shims. */
export function bundle(options: BundleOptions): Promise<BuildResult> {
  return build(bundleOptions(options));
}
