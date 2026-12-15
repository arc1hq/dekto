import { join } from "node:path";
import { performance } from "node:perf_hooks";
import {
  type BuildFailure,
  type BuildResult,
  context,
  type Metafile,
  type OutputFile,
} from "esbuild";
import type { AppSources } from "./app-sources.js";
import { listAssets } from "./assets.js";
import type { BundleFiles } from "./bundle-files.js";
import { bundleOptions, entryPointFrom } from "./bundler.js";
import type { DevSettings } from "./config.js";
import { fontWarnings } from "./fonts.js";
import { errorMessage } from "./fs-errors.js";
import {
  buildFailure,
  type MappedError,
  mapBuildMessage,
} from "./mapped-error.js";
import { Rebuilds } from "./rebuilds.js";
import { type LoadedRefresh, sentence } from "./refresh-builds.js";
import { RefreshCompileError } from "./refresh-compile.js";
import type { SessionInput } from "./session.js";

/** What {@link watchBuilds} builds, and who hears of it. */
export interface WatchOptions {
  readonly settings: Pick<DevSettings, "app" | "entry">;
  readonly files: BundleFiles;
  readonly sources: AppSources;
  /** `null` with Fast Refresh turned off: every build is a bundle, and nothing more is said. */
  readonly refresh: LoadedRefresh | null;
  /**
   * The number of the build whose full script the app runs when a build is reported, if it
   * runs one (`baseOf`).
   */
  readonly base: () => number | null;
  readonly report: (input: SessionInput) => void;
}

/**
 * Builds the app's development bundle now and after every change to a source or asset file,
 * and reports each build. The returned function stops that; no bundle is written after it
 * is called.
 */
export async function watchBuilds({
  settings,
  files,
  sources,
  refresh,
  base,
  report,
}: WatchOptions): Promise<() => Promise<void>> {
  let build = 0;
  let stopped = false;
  let read: string[] = [];
  const options = bundleOptions({
    entry: entryPointFrom(settings.app, settings.entry),
    outfile: join(files.directory, "app.js"),
    production: false,
    write: false,
  });
  const bundles = await context({
    ...options,
    absWorkingDir: settings.app,
    logLevel: "silent",
    metafile: refresh !== null,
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
  const make = async (isRetry = false): Promise<Made> => {
    read = [];
    const result: Built = await bundles.rebuild().catch(failedBuild);
    const { errors, metafile, outputFiles } = result;
    const script = outputFiles?.find(({ path }) => path.endsWith(".js"));
    const map = outputFiles?.find(({ path }) => path.endsWith(".map"));
    if (errors.length > 0 || script === undefined || map === undefined)
      return { result, write: null };
    const writeBundle = () => files.write(build, script.contents, map.text);
    if (refresh === null)
      return { result, write: () => ({ bundle: writeBundle() }) };
    const withoutRefresh = (unavailable: string): Made => ({
      result,
      write: () => ({ bundle: writeBundle(), refresh: { unavailable } }),
    });
    if ("unavailable" in refresh) return withoutRefresh(refresh.unavailable);
    if (metafile === undefined) throw new Error("the build has no metafile");
    try {
      const linked = await refresh.link({
        build,
        metafile,
        script: script.contents,
      });
      return { result, write: () => refresh.write(linked, files, base()) };
    } catch (error) {
      // The files have changed since the bundle was built, so it is out of date already. Made
      // again, it says what is wrong with them now, if anything is.
      if (!isRetry && !(error instanceof RefreshCompileError))
        return make(true);
      return withoutRefresh(sentence(errorMessage(error)));
    }
  };
  const buildOnce = async () => {
    build += 1;
    report({ type: "build_started", build });
    const startedAt = performance.now();
    const made = await make();
    const milliseconds = performance.now() - startedAt;
    if (!stopped)
      report(buildReport(settings.app, sources, { made, build, milliseconds }));
    return { read, succeeded: made.result.errors.length === 0 };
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
  readonly metafile?: Metafile | undefined;
};

/** A build that has ended. */
interface Made {
  readonly result: Built;
  /** Writes what the app is loaded with, or refreshed. `null` if the build failed. */
  readonly write: (() => Written) | null;
}

/** What was written of a build, as `build_succeeded` names it. */
type Written = Pick<
  Extract<SessionInput, { readonly type: "build_succeeded" }>,
  "bundle" | "refresh"
>;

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
  app: string,
  sources: AppSources,
  finished: {
    readonly made: Made;
    readonly build: number;
    readonly milliseconds: number;
  },
): SessionInput {
  const { made, build, milliseconds } = finished;
  const { result, write } = made;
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
  if (write === null) return failed([...errors, ...warnings]);
  let written: Written;
  try {
    written = write();
  } catch (error) {
    const reason = errorMessage(error);
    return failed([buildFailure(`cannot write the bundle: ${reason}`)]);
  }
  const assets = listAssets(app)?.directory ?? null;
  return {
    type: "build_succeeded",
    build,
    ...written,
    assets,
    milliseconds,
    // The runner skips a bad font with a warning, so it never fails a dev build.
    warnings: [...warnings, ...fontWarnings(assets)],
  };
}
