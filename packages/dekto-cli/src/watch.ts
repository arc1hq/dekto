import { join } from "node:path";
import { performance } from "node:perf_hooks";
import {
  type BuildFailure,
  type BuildResult,
  context,
  type OutputFile,
} from "esbuild";
import type { AppSources } from "./app-sources.js";
import { listAssets } from "./assets.js";
import type { BundleFiles } from "./bundle-files.js";
import { bundleOptions } from "./bundler.js";
import type { DevSettings } from "./config.js";
import { fontWarnings } from "./fonts.js";
import { errorMessage } from "./fs-errors.js";
import {
  buildFailure,
  type MappedError,
  mapBuildMessage,
} from "./mapped-error.js";
import { Rebuilds } from "./rebuilds.js";
import type { SessionInput } from "./session.js";

/**
 * Builds the app's development bundle now and after every change to a source or asset file,
 * and reports each build. The returned function stops that; no bundle is written after it
 * is called.
 */
export async function watchBuilds(
  settings: DevSettings,
  files: BundleFiles,
  sources: AppSources,
  report: (input: SessionInput) => void,
): Promise<() => Promise<void>> {
  let build = 0;
  let stopped = false;
  let read: string[] = [];
  const options = bundleOptions({
    entry: settings.entry,
    outfile: join(files.directory, "app.js"),
    production: false,
    write: false,
  });
  const bundles = await context({
    ...options,
    absWorkingDir: settings.app,
    logLevel: "silent",
    plugins: [
      {
        name: "dekto-read",
        setup(builder) {
          // esbuild's metafile says the same, but not of a build that fails.
          builder.onLoad({ filter: /.*/, namespace: "file" }, ({ path }) => {
            read.push(path);
            return undefined;
          });
        },
      },
      ...options.plugins,
    ],
  });
  const buildOnce = async () => {
    build += 1;
    read = [];
    report({ type: "build_started", build });
    const startedAt = performance.now();
    const result = await bundles.rebuild().catch(failedBuild);
    const milliseconds = performance.now() - startedAt;
    if (!stopped)
      report(
        buildReport(settings, files, sources, { result, build, milliseconds }),
      );
    return { read, succeeded: result.errors.length === 0 };
  };
  const rebuilds = new Rebuilds({
    app: settings.app,
    build: buildOnce,
    failed: (message) => report({ type: "watch_failed", message }),
  });
  rebuilds.start();
  return async () => {
    stopped = true;
    rebuilds.stop();
    await bundles.dispose();
  };
}

/** The result of one build, as far as it is used. */
type Built = Pick<BuildResult, "errors" | "warnings"> & {
  readonly outputFiles?: readonly OutputFile[] | undefined;
};

/** What there is of a build that esbuild gave up on. */
function failedBuild(error: unknown): Built {
  if (isBuildFailure(error)) return error;
  // esbuild itself is gone.
  const text = errorMessage(error);
  const none = { id: "", pluginName: "", notes: [], detail: undefined };
  return { errors: [{ ...none, text, location: null }], warnings: [] };
}

/** Whether esbuild rejected with the messages of a build that failed. */
export function isBuildFailure(error: unknown): error is BuildFailure {
  return (
    error instanceof Error &&
    "errors" in error &&
    Array.isArray(error.errors) &&
    "warnings" in error &&
    Array.isArray(error.warnings)
  );
}

function buildReport(
  settings: DevSettings,
  files: BundleFiles,
  sources: AppSources,
  finished: {
    readonly result: Built;
    readonly build: number;
    readonly milliseconds: number;
  },
): SessionInput {
  const { result, build, milliseconds } = finished;
  const errors = result.errors.map((message) =>
    mapBuildMessage(message, "build", sources),
  );
  const warnings = result.warnings.map((message) =>
    mapBuildMessage(message, "warning", sources),
  );
  const failed = (all: readonly MappedError[]): SessionInput => ({
    type: "build_failed",
    build,
    errors: all,
  });
  const script = result.outputFiles?.find(({ path }) => path.endsWith(".js"));
  const map = result.outputFiles?.find(({ path }) => path.endsWith(".map"));
  if (errors.length > 0 || script === undefined || map === undefined)
    return failed([...errors, ...warnings]);
  let bundle: string;
  try {
    bundle = files.write(build, script.contents, map.text);
  } catch (error) {
    const reason = errorMessage(error);
    return failed([buildFailure(`cannot write the bundle: ${reason}`)]);
  }
  const assets = listAssets(settings.app)?.directory ?? null;
  return {
    type: "build_succeeded",
    build,
    bundle,
    assets,
    milliseconds,
    // The runner skips a bad font with a warning, so it never fails a dev build.
    warnings: [...warnings, ...fontWarnings(assets)],
  };
}
