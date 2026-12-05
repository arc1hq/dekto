import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { type BuildFailure, type BuildResult, build } from "esbuild";
import { AppSources } from "./app-sources.js";
import { bundleOptions } from "./bundler.js";
import { ConfigError, type DevSettings } from "./config.js";
import type { DektoPackage } from "./dekto-package.js";
import { errorCode } from "./fs-errors.js";
import { type MappedError, mapBuildMessage } from "./mapped-error.js";
import {
  ASSETS_DIR,
  BUNDLE_PATH,
  type Manifest,
  UpdateError,
} from "./update-manifest.js";
import { writePackage } from "./update-package.js";
import { isBuildFailure } from "./watch.js";

/** Where `dekto build` writes, relative to the app, without `--out`. */
export const DEFAULT_OUT = "dist/update";

/** What `dekto build` made, or why it made nothing. */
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

/** The app's production bundle and its source map, or why there is none. */
export type ProductionBundle =
  | {
      readonly type: "built";
      readonly script: Uint8Array;
      readonly map: Uint8Array;
      readonly warnings: readonly MappedError[];
    }
  | { readonly type: "failed"; readonly errors: readonly MappedError[] };

/**
 * Bundles the app for production, in memory: minified, NODE_ENV production, the same
 * esbuild options as every other bundle. `outfile` is where the bundle is to go, which the
 * source map's paths are relative to. Writes nothing.
 */
export async function bundleForProduction(
  settings: DevSettings,
  outfile: string,
): Promise<ProductionBundle> {
  const sources = new AppSources(settings.app);
  const options = bundleOptions({
    entry: settings.entry,
    outfile,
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
  return {
    type: "built",
    script: script.contents,
    map: map.contents,
    warnings,
  };
}

/** The source map's path for the package at `out`: beside it, never in it. */
export function mapPath(out: string): string {
  return join(`${out}.map`, `${BUNDLE_PATH}.map`);
}

/**
 * Bundles the app for production ({@link bundleForProduction}) and writes it with the app's
 * assets as an unsigned update package at `out`, and its source map at {@link mapPath}.
 */
export async function buildUpdate(
  settings: DevSettings,
  dekto: DektoPackage | null,
  { sequence, out }: { readonly sequence: number; readonly out: string },
): Promise<BuildUpdateResult> {
  const { appId } = settings;
  if (appId === undefined)
    throw new ConfigError(
      'an update names its app: set package.json "dekto".app, for example "com.example.notes"',
    );
  if (dekto === null)
    throw new ConfigError(
      "no dekto resolves from the app's entry, so the runner an update needs is unknown; install dekto",
    );
  const bundled = await bundleForProduction(settings, join(out, BUNDLE_PATH));
  if (bundled.type === "failed") return bundled;
  const { script, map, warnings } = bundled;
  const manifest = writePackage(out, {
    app: appId,
    sequence,
    runner: dekto,
    bundle: script,
    assets: join(settings.app, ASSETS_DIR),
    ...(settings.native === undefined
      ? {}
      : { modules: settings.native.modules }),
  });
  const mapFile = mapPath(out);
  try {
    mkdirSync(dirname(mapFile), { recursive: true });
    writeFileSync(mapFile, map);
  } catch (error) {
    throw new UpdateError(
      `the package is at ${out}, but its source map cannot be written to ${mapFile} (${errorCode(error)})`,
    );
  }
  return { type: "built", manifest, out, map: mapFile, warnings };
}
