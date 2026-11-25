import { join } from "node:path";
import { performance } from "node:perf_hooks";
import { type BuildOptions, type BuildResult, context } from "esbuild";
import type { AppSources } from "./app-sources.js";
import { assetWatcher, listAssets } from "./assets.js";
import type { BundleFiles } from "./bundle-files.js";
import { bundleOptions } from "./bundler.js";
import type { DevSettings } from "./config.js";
import {
  buildFailure,
  type MappedError,
  mapBuildMessage,
} from "./mapped-error.js";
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
  let startedAt = 0;
  let stopped = false;
  const options = bundleOptions({
    entry: settings.entry,
    outfile: join(files.directory, "app.js"),
    production: false,
    write: false,
  });
  const watched = await context({
    ...options,
    absWorkingDir: settings.app,
    logLevel: "silent",
    plugins: [
      ...options.plugins,
      assetWatcher(settings.app, settings.entry),
      {
        name: "tansy-report",
        setup(builder) {
          builder.onStart(() => {
            build += 1;
            startedAt = performance.now();
            report({ type: "build_started", build });
          });
          // esbuild starts the next build only after this has settled.
          builder.onEnd((result) => {
            if (stopped) return;
            report(
              buildReport(settings, files, sources, {
                result,
                build,
                milliseconds: performance.now() - startedAt,
              }),
            );
          });
        },
      },
    ],
  });
  await watched.watch();
  return async () => {
    stopped = true;
    await watched.dispose();
  };
}

function buildReport(
  settings: DevSettings,
  files: BundleFiles,
  sources: AppSources,
  finished: {
    readonly result: BuildResult<BuildOptions>;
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
    const reason = error instanceof Error ? error.message : `${error}`;
    return failed([buildFailure(`cannot write the bundle: ${reason}`)]);
  }
  return {
    type: "build_succeeded",
    build,
    bundle,
    assets: listAssets(settings.app)?.directory ?? null,
    milliseconds,
    warnings,
  };
}
