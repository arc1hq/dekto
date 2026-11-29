import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { type BuildFailure, type BuildResult, build } from "esbuild";
import { AppSources } from "./app-sources.js";
import { bundleOptions } from "./bundler.js";
import { ConfigError, type DevSettings } from "./config.js";
import { type MappedError, mapBuildMessage } from "./mapped-error.js";
import type { TansyPackage } from "./tansy-package.js";
import {
  ASSETS_DIR,
  BUNDLE_PATH,
  errorCode,
  type Manifest,
  UpdateError,
} from "./update-manifest.js";
import { writePackage } from "./update-package.js";
import { isBuildFailure } from "./watch.js";

/** Where `tansy build` writes, relative to the app, without `--out`. */
export const DEFAULT_OUT = "dist/update";

/** What `tansy build` made, or why it made nothing. */
export type BuildUpdateResult =
  | {
      readonly type: "built";
      readonly manifest: Manifest;
      /** The package directory. */
      readonly out: string;
      /** The bundle's source map, outside the package. */
      readonly map: string;
      readonly warnings: readonly MappedError[];
    }
  | { readonly type: "failed"; readonly errors: readonly MappedError[] };

/** The source map's path for the package at `out`: beside it, never in it. */
export function mapPath(out: string): string {
  return join(`${out}.map`, `${BUNDLE_PATH}.map`);
}

/**
 * Bundles the app for production (minified, NODE_ENV production, the same esbuild options
 * as every other bundle) and writes it with the app's assets as an unsigned update package
 * at `out`, and its source map at {@link mapPath}.
 */
export async function buildUpdate(
  settings: DevSettings,
  tansy: TansyPackage | null,
  { sequence, out }: { readonly sequence: number; readonly out: string },
): Promise<BuildUpdateResult> {
  const { appId } = settings;
  if (appId === undefined)
    throw new ConfigError(
      'an update names its app: set package.json "tansy".app, for example "com.example.notes"',
    );
  if (tansy === null)
    throw new ConfigError(
      "no tansy resolves from the app's entry, so the runner an update needs is unknown; install tansy",
    );
  const sources = new AppSources(settings.app);
  const options = bundleOptions({
    entry: settings.entry,
    outfile: join(out, BUNDLE_PATH),
    production: true,
    write: false,
  });
  let result: BuildResult | BuildFailure;
  try {
    result = await build({
      ...options,
      absWorkingDir: settings.app,
      logLevel: "silent",
    });
  } catch (error) {
    if (!isBuildFailure(error)) throw error;
    result = error;
  }
  const warnings = result.warnings.map((message) =>
    mapBuildMessage(message, "warning", sources),
  );
  const errors = result.errors.map((message) =>
    mapBuildMessage(message, "build", sources),
  );
  const outputs = "outputFiles" in result ? result.outputFiles : undefined;
  const script = outputs?.find(({ path }) => path.endsWith(".js"));
  const map = outputs?.find(({ path }) => path.endsWith(".map"));
  if (errors.length > 0 || script === undefined || map === undefined)
    return { type: "failed", errors: [...errors, ...warnings] };
  const manifest = writePackage(out, {
    app: appId,
    sequence,
    runner: tansy,
    bundle: script.contents,
    assets: join(settings.app, ASSETS_DIR),
  });
  const mapFile = mapPath(out);
  try {
    mkdirSync(dirname(mapFile), { recursive: true });
    writeFileSync(mapFile, map.contents);
  } catch (error) {
    throw new UpdateError(
      `the package is at ${out}, but its source map cannot be written to ${mapFile} (${errorCode(error)})`,
    );
  }
  return { type: "built", manifest, out, map: mapFile, warnings };
}
