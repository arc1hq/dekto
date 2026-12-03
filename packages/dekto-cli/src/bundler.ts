import { readFile } from "node:fs/promises";
import { basename } from "node:path";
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

/**
 * Scope absent-global folding to the pinned dependency sources, preserving app names. Frames
 * in them map to the files as they are on disk.
 */
export function hostPlugins(): NonNullable<BuildOptions["plugins"]> {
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
            const { code: contents } = await transform(source, {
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
                // React and scheduler module start/stop and reconciler DevTools injection are skipped.
                __REACT_DEVTOOLS_GLOBAL_HOOK__: "undefined",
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
