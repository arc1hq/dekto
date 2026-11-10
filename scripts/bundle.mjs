import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { build, transform } from "esbuild";

/** Resolve optional browser/debug probes at build time; the host has none. */
export function hostDefines(production) {
  return {
    "process.env.NODE_ENV": JSON.stringify(
      production ? "production" : "development",
    ),
  };
}

/** Scope absent-global folding to the pinned dependency sources, preserving app names. */
export function hostPlugins() {
  return [
    {
      name: "tansy-react-probes",
      setup(builder) {
        builder.onLoad(
          {
            filter:
              /[/\\](react|react-reconciler|scheduler)[/\\]cjs[/\\].*\.js$/,
          },
          async ({ path }) => {
            const result = await transform(await readFile(path, "utf8"), {
              loader: "js",
              define: {
                // React/reconciler reportGlobalError: absent window skips ErrorEvent dispatch.
                window: "undefined",
                // reportGlobalError falls back to console.error without reportError.
                reportError: "undefined",
                // Reconciler AbortControllerLocal uses its built-in signal fallback.
                AbortController: "undefined",
                // React and scheduler module start/stop and reconciler DevTools injection are skipped.
                __REACT_DEVTOOLS_GLOBAL_HOOK__: "undefined",
                // warnIfUpdatesNotWrappedWithActDEV: absent flag disables act warnings.
                IS_REACT_ACT_ENVIRONMENT: "false",
              },
            });
            // Without folding, the Proxy bare realm records each absent-global typeof
            // probe. All branches above match native absence; app identifiers are untouched.
            return { contents: result.code, loader: "js" };
          },
        );
      },
    },
  ];
}

/** Reusable classic-script build for the embedded host, with no platform shims. */
export function bundle({ entry, outfile, production = true, write = true }) {
  return build({
    entryPoints: [entry],
    outfile,
    bundle: true,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    sourcemap: "external",
    minify: production,
    jsx: "automatic",
    conditions: ["default"],
    define: hostDefines(production),
    plugins: hostPlugins(),
    write,
  });
}
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const example of ["counter", "stall", "gallery"])
    for (const production of [true, false])
      await bundle({
        entry: fileURLToPath(
          new URL(`../examples/${example}/src/index.tsx`, import.meta.url),
        ),
        outfile: fileURLToPath(
          new URL(
            `../examples/${example}/dist/${example}${production ? "" : ".development"}.js`,
            import.meta.url,
          ),
        ),
        production,
      });
}
