import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { type BuildFailure, type BuildResult, build } from "esbuild";
import { AppSources } from "./app-sources.js";
import { bundleOptions, entryPointFrom } from "./bundler.js";
import { ConfigError, type DevSettings } from "./config.js";
import type { DektoPackage } from "./dekto-package.js";
import { errorCode, errorMessage } from "./fs-errors.js";
import { type MappedError, mapBuildMessage } from "./mapped-error.js";
import { readModuleTypesHeader } from "./module-types.js";
import { moduleTypesPath } from "./module-types-file.js";
import { type ModuleVersions, sortedModules } from "./native-modules.js";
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
    entry: entryPointFrom(settings.app, settings.entry),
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
 * With `"dekto".native`, the header of its module types file adds a warning for each
 * module it states newer than package.json needs ({@link newerModuleTexts}).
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
      "no @dekto/core resolves from the app's entry, so the runner an update needs is unknown; install @dekto/core",
    );
  // Resolved before any work, so a path outside the app is refused first.
  const types =
    settings.native === undefined
      ? null
      : {
          needs: settings.native.modules,
          path: moduleTypesPath(settings.app, settings.native),
        };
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
  const newer =
    types === null ? [] : headerWarnings(settings.app, types.needs, types.path);
  return {
    type: "built",
    manifest,
    out,
    map: mapFile,
    warnings: [...warnings, ...newer],
  };
}

/** The title of a warning that a native module is newer than package.json needs. */
export const NEWER_MODULE_TITLE = "A native module is newer than the app needs";

/**
 * One text for each module of `needs`, by name, that `present` has at a version V newer
 * than the minimum M package.json states: the types in `types` are V's, and an update
 * that states M may run on a runner with M, which lacks what V added (docs/dev.md "Module
 * types on start"). It is a warning: authors raise a module first and its minimum when
 * they ship. A module `present` lacks or has older is the module check's to refuse.
 */
export function newerModuleTexts(
  needs: ModuleVersions,
  present: ModuleVersions,
  types: string,
): string[] {
  const texts: string[] = [];
  for (const [name, needed] of sortedModules(needs)) {
    const version = present.get(name);
    if (version === undefined || version <= needed) continue;
    texts.push(
      `The app's runner has ${name} ${version}, but package.json "dekto".native needs only ${name} ${needed}; the types in ${types} are ${name} ${version}'s, so a bundle that uses what ${name} ${version} added fails on a runner with ${name} ${needed}. Raise "dekto".native.modules.${name} to ${version}, or use only what ${name} ${needed} has.`,
    );
  }
  return texts;
}

/** A warning with no place in the app's sources. */
export function plainWarning(title: string, message: string): MappedError {
  return {
    kind: "warning",
    title,
    message,
    frames: [],
    excerpt: null,
    componentStack: [],
    truncated: false,
  };
}

/**
 * The newer-module warnings the header of the module types file at `path` gives: none
 * without the file or without a header dekto writes, since only the header states which
 * versions the types are.
 */
function headerWarnings(
  app: string,
  needs: ModuleVersions,
  path: string,
): MappedError[] {
  const shown = relative(app, path);
  let text: string;
  try {
    text = readFileSync(path, "utf8");
  } catch (error) {
    if (errorCode(error) === "ENOENT") return [];
    return [
      plainWarning(
        "The module types were not read",
        `cannot read ${shown} (${errorMessage(error)}), so the module versions its types are of were not compared with package.json "dekto".native`,
      ),
    ];
  }
  const header = readModuleTypesHeader(text);
  if (header === null) return [];
  return newerModuleTexts(needs, header.modules, shown).map((message) =>
    plainWarning(NEWER_MODULE_TITLE, message),
  );
}
