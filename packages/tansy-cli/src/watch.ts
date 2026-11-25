import { join } from "node:path";
import { performance } from "node:perf_hooks";
import {
  type BuildOptions,
  type BuildResult,
  context,
  formatMessages,
  type Message,
} from "esbuild";
import { assetWatcher, listAssets } from "./assets.js";
import type { BundleFiles } from "./bundle-files.js";
import { bundleOptions } from "./bundler.js";
import type { DevSettings } from "./config.js";
import type { SessionInput } from "./session.js";

/**
 * Builds the app's development bundle now and after every change to a source or asset file,
 * and reports each build. The returned function stops that; no bundle is written after it
 * is called.
 */
export async function watchBuilds(
  settings: DevSettings,
  files: BundleFiles,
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
          builder.onEnd(async (result) => {
            if (stopped) return;
            report(
              await buildReport(settings, files, {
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

async function buildReport(
  settings: DevSettings,
  files: BundleFiles,
  finished: {
    readonly result: BuildResult<BuildOptions>;
    readonly build: number;
    readonly milliseconds: number;
  },
): Promise<SessionInput> {
  const { result, build, milliseconds } = finished;
  const script = result.outputFiles?.find(({ path }) => path.endsWith(".js"));
  const map = result.outputFiles?.find(({ path }) => path.endsWith(".map"));
  if (result.errors.length > 0 || script === undefined || map === undefined)
    return {
      type: "build_failed",
      build,
      report: [
        await formatted(result.errors, "error"),
        await formatted(result.warnings, "warning"),
      ]
        .filter((text) => text !== "")
        .join("\n"),
    };
  let bundle: string;
  try {
    bundle = files.write(build, script.contents, map.text);
  } catch (error) {
    const reason = error instanceof Error ? error.message : `${error}`;
    return {
      type: "build_failed",
      build,
      report: `Cannot write the bundle: ${reason}`,
    };
  }
  return {
    type: "build_succeeded",
    build,
    bundle,
    assets: listAssets(settings.app)?.directory ?? null,
    milliseconds,
    warnings: await formatted(result.warnings, "warning"),
  };
}

async function formatted(
  messages: Message[],
  kind: "error" | "warning",
): Promise<string> {
  const { stderr } = process;
  const texts = await formatMessages(messages, {
    kind,
    color: stderr.isTTY && stderr.hasColors(),
    ...(stderr.isTTY ? { terminalWidth: stderr.columns } : {}),
  });
  return texts.join("").trimEnd();
}
