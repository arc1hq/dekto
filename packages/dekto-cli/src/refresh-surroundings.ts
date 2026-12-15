import { hash } from "node:crypto";
import { readFileSync, type Stats, statSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { listAssets } from "./assets.js";

// What an app is made of beside its modules, by the name people read: the path from the app's
// directory. A running app cannot take a change of any of it, so a digest of each goes with
// every build (docs/decisions/HOT-1.md).

/** The files esbuild reads for a module beside its own text: the nearest of each counts. */
const CONFIGURATION = ["package.json", "tsconfig.json"];

/** What a tsconfig.json says it builds on, in a file that may have comments. */
const EXTENDS = /"extends"\s*:\s*(\[[^\]]*\]|"(?:[^"\\]|\\.)*")/g;

const STRING = /"(?:[^"\\]|\\.)*"/g;

/**
 * Digests of the package.json and the tsconfig.json of the app and of the `modules`, which are
 * absolute paths, and of what those tsconfig.json files extend. Packages that were installed
 * are left out: nobody edits them.
 */
export function configurationOf(
  app: string,
  modules: Iterable<string>,
): Record<string, string> {
  const found = new Map<string, string>();
  const read = (path: string) => {
    if (found.has(path)) return;
    const text = textOf(path);
    if (text === null) return;
    found.set(path, hash("sha256", text));
    if (!path.endsWith("package.json"))
      for (const base of basesOf(path, text)) read(base);
  };
  const directories = new Set([app]);
  for (const module of modules)
    if (!module.split(sep).includes("node_modules"))
      directories.add(dirname(module));
  const nearest = new Map<string, string | null>();
  for (const name of CONFIGURATION)
    for (const directory of directories) {
      const path = nearestOf(name, directory, nearest);
      if (path !== null) read(path);
    }
  return Object.fromEntries(
    [...found].map(([path, digest]) => [relative(app, path), digest]),
  );
}

/**
 * What tells one state of the app's assets from another. Their content is not read, since
 * there can be much of it; as for `Rebuilds`, a file that was written again is another.
 */
export function assetsOf(app: string): Record<string, string> {
  const assets = listAssets(app);
  if (assets === null) return {};
  return {
    [relative(app, assets.directory)]: "",
    ...Object.fromEntries(
      assets.files.map((path) => [relative(app, path), stampOf(path)]),
    ),
  };
}

/** The file `name` in `directory` or the closest one above it; `known` is by path. */
function nearestOf(
  name: string,
  directory: string,
  known: Map<string, string | null>,
): string | null {
  const path = join(directory, name);
  let found = known.get(path);
  if (found === undefined) {
    const above = dirname(directory);
    if (isFile(path)) found = path;
    else found = above === directory ? null : nearestOf(name, above, known);
    known.set(path, found);
  }
  return found;
}

/** The files that the tsconfig.json at `path` extends, as far as they are there. */
function basesOf(path: string, text: string): string[] {
  const named = [...text.matchAll(EXTENDS)].flatMap(([, value = ""]) =>
    [...value.matchAll(STRING)].map(([literal]) => literal),
  );
  return named.flatMap((literal) => {
    let name: string;
    try {
      name = JSON.parse(literal);
    } catch {
      return [];
    }
    const isPath = isAbsolute(name) || /^\.\.?(?:\/|$)/.test(name);
    for (const candidate of [name, `${name}.json`, `${name}/tsconfig.json`]) {
      const base = isPath
        ? resolve(dirname(path), candidate)
        : resolvedPackageFile(path, candidate);
      if (base !== null && isFile(base)) return [base];
    }
    return [];
  });
}

/** Where Node finds a file of a package from `path`. */
function resolvedPackageFile(path: string, specifier: string): string | null {
  try {
    return createRequire(path).resolve(specifier);
  } catch {
    return null;
  }
}

function textOf(path: string): string | null {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return null;
  }
}

function isFile(path: string): boolean {
  return statsOf(path)?.isFile() ?? false;
}

/** "" if the file is gone by now, for which there is another build. */
function stampOf(path: string): string {
  const stats = statsOf(path);
  return stats === null ? "" : `${stats.ino} ${stats.size} ${stats.mtimeMs}`;
}

function statsOf(path: string): Stats | null {
  try {
    return statSync(path);
  } catch {
    return null;
  }
}
