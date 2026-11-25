import { readFile } from "node:fs/promises";
import { type BuildOptions, type BuildResult, build, transform } from "esbuild";

// `scripts/bundle.mjs` runs this file without a build step, so it imports no sibling
// module and uses only types Node can strip.

/** Resolve optional browser/debug probes at build time; the host has none. */
export function hostDefines(production: boolean): Record<string, string> {
  return {
    "process.env.NODE_ENV": JSON.stringify(
      production ? "production" : "development",
    ),
  };
}

/** Scope absent-global folding to the pinned dependency sources, preserving app names. */
export function hostPlugins(): NonNullable<BuildOptions["plugins"]> {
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

/** Where a bundle comes from, where it goes and which React it carries. */
export interface BundleOptions {
  readonly entry: string;
  readonly outfile: string;
  readonly production?: boolean;
  readonly write?: boolean;
}

/** The one description of an app bundle, shared by one-off builds and `tansy dev`. */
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
    sourcemap: "external",
    minify: production,
    jsx: "automatic",
    conditions: ["default"],
    define: hostDefines(production),
    plugins: hostPlugins(),
    write,
  } satisfies BuildOptions;
}

/** Reusable classic-script build for the embedded host, with no platform shims. */
export function bundle(options: BundleOptions): Promise<BuildResult> {
  return build(bundleOptions(options));
}
